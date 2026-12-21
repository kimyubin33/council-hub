//! Local rule selection. A response is released only after checking the full
//! selection against this request. The original text never comes from Gemma.
use super::*;
use core_types::rules::{Book, search};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    key: String,
    title: String,
    body: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    question: String,
    articles: Vec<Candidate>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub key: String,
    pub summary: String,
}

pub fn request(book: &Book<'_>, question: &str) -> Result<Request, Error> {
    if question.trim().is_empty() || question.len() > 2048 || search::needs_interpretation(question)
    {
        return Err(Error::Rejected);
    }
    let mut input = Input {
        question: question.to_owned(),
        articles: vec![],
    };
    for a in search::candidates(book, question) {
        input.articles.push(Candidate {
            key: a.key.clone(),
            title: a.title.into(),
            body: a.text.trim().into(),
        });
        // Keep complete articles in rank order within the adapter's input limit.
        if serde_json::to_vec(&input)
            .map_err(|_| Error::Rejected)?
            .len()
            > 8192
        {
            input.articles.pop();
            break;
        }
    }
    if input.articles.is_empty() {
        return Err(Error::Rejected);
    }
    let text = serde_json::to_string(&input).map_err(|_| Error::Rejected)?;
    Request::new(Task::FindRule, vec![Message::User(text)], 192).map_err(|_| Error::Rejected)
}

pub(super) struct Check {
    input: Input,
    pub output: String,
}
impl Check {
    pub fn new(request: &Request) -> Result<Self, Error> {
        let [Message::User(s)] = request.messages() else {
            return Err(Error::Rejected);
        };
        let input: Input = serde_json::from_str(s).map_err(|_| Error::Rejected)?;
        if !(1..=5).contains(&input.articles.len())
            || input.question.trim().is_empty()
            || search::needs_interpretation(&input.question)
            || input
                .articles
                .iter()
                .any(|a| a.title.trim().is_empty() || a.body.trim().is_empty() || a.key.is_empty())
        {
            return Err(Error::Rejected);
        }
        Ok(Self {
            input,
            output: String::new(),
        })
    }
    pub fn schema(&self) -> Value {
        let mut keys = self
            .input
            .articles
            .iter()
            .map(|a| a.key.as_str())
            .collect::<Vec<_>>();
        keys.push("none");
        json!({"type":"object","properties":{"key":{"type":"string","enum":keys},
          "summary":{"type":"string"}},"required":["key","summary"],"additionalProperties":false})
    }
    pub fn checked(&self) -> Result<String, Error> {
        let answer: Selection =
            serde_json::from_str(&self.output).map_err(|_| Error::InvalidResponse)?;
        let a = self
            .input
            .articles
            .iter()
            .find(|a| a.key == answer.key)
            .ok_or(Error::InvalidResponse)?;
        let summary = answer.summary.trim();
        if summary.is_empty()
            || summary.chars().count() > 140
            || summary.chars().any(char::is_control)
            || summary.contains(['<', '>', '[', ']', '\u{2028}', '\u{2029}'])
            || crate::amounts::mentions_amount(summary)
        {
            return Err(Error::InvalidResponse);
        }
        // Do not let a second citation or invented number hide in the summary.
        let compact = summary.split_whitespace().collect::<String>();
        if compact
            .split('조')
            .take(compact.matches('조').count())
            .any(|s| s.ends_with(char::is_numeric))
            || summary
                .split(|c: char| !c.is_numeric())
                .filter(|s| !s.is_empty())
                .any(|n| {
                    !a.body.lines().any(|line| {
                        let text = line.trim_start();
                        let text = text
                            .trim_start_matches(|c: char| c.is_ascii_digit())
                            .strip_prefix(". ")
                            .unwrap_or(text);
                        text.split(|c: char| !c.is_numeric()).any(|s| s == n)
                    })
                })
        {
            return Err(Error::InvalidResponse);
        }
        serde_json::to_string(&answer).map_err(|_| Error::InvalidResponse)
    }
}

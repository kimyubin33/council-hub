//! Never stream partial OCR fields. Match each completed suggestion to the
//! source, including the total label, before letting a human review the fields.
use super::*;

pub(super) fn schema() -> Value {
    json!({"type":"object","properties":{
        "date":{"type":"string"},"vendor":{"type":"string"},"total":{"type":"string"}},
        "required":["date","vendor","total"],"additionalProperties":false})
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    date: String,
    vendor: String,
    total: String,
}

pub(super) struct Check {
    source: String,
    pub(super) output: String,
}

fn date(line: &str) -> Option<String> {
    let mut n = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|v| !v.is_empty());
    let (year, month, day) = (n.next()?, n.next()?, n.next()?);
    if year.len() != 4 || month.len() > 2 || day.len() > 2 {
        return None;
    }
    let value = time::Date::from_calendar_date(
        year.parse().ok()?,
        month.parse::<u8>().ok()?.try_into().ok()?,
        day.parse().ok()?,
    )
    .ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        value.year(),
        u8::from(value.month()),
        value.day()
    ))
}

fn has_total(line: &str, total: &str) -> bool {
    let compact = line.replace([',', ' '], "");
    ["합계", "결제금액", "총액", "승인금액"]
        .iter()
        .any(|label| {
            compact.strip_prefix(label).is_some_and(|suffix| {
                suffix
                    .trim_start_matches([':', '：', '₩'])
                    .trim_end_matches('원')
                    == total
            })
        })
}

impl Check {
    pub(super) fn new(source: &str) -> Self {
        Self {
            source: source.into(),
            output: String::new(),
        }
    }
    pub(super) fn checked(&self) -> Result<String, Error> {
        let f: Fields = serde_json::from_str(&self.output).map_err(|_| Error::InvalidResponse)?;
        let valid_date = f.date == "미상"
            || self
                .source
                .lines()
                .any(|s| date(s).as_ref() == Some(&f.date));
        let valid_vendor = f.vendor == "미상"
            || (!f.vendor.trim().is_empty()
                && !f.vendor.chars().any(char::is_control)
                && self.source.lines().any(|s| {
                    s.trim() == f.vendor
                        || s.split_once("상호").is_some_and(|(_, v)| {
                            v.trim_start_matches(['명', ' ', ':', '：']).trim() == f.vendor
                        })
                }));
        let valid_total = f.total == "미상"
            || (!f.total.is_empty()
                && f.total.bytes().all(|c| c.is_ascii_digit())
                && self.source.lines().any(|s| has_total(s, &f.total)));
        if !valid_date || !valid_vendor || !valid_total {
            return Err(Error::InvalidResponse);
        }
        serde_json::to_string(&f).map_err(|_| Error::InvalidResponse)
    }
}

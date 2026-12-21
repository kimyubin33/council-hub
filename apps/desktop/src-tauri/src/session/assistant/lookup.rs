//! Only the current rulebook and local AI preference are read from the server.
//! Neither the question nor a room context is sent there for rule lookup.
use super::*;
use ai::{
    AiProvider, Event,
    ollama::{Ollama, lookup},
};
use core_types::rules::{self, search};
use futures_util::StreamExt;

const STALE: &str = "규율이 변경되었습니다. 규율을 다시 불러온 뒤 질문하세요.";

fn source(current: &Value) -> Result<&str, &'static str> {
    match current["edition"].as_u64() {
        Some(0) => Ok(rules::DRAFT),
        Some(_) => current["source"].as_str().ok_or(BAD_DATA),
        None => Err(BAD_DATA),
    }
}
fn verify(
    current: &Value,
    fresh: &Value,
    question: &str,
    selection: &lookup::Selection,
) -> Result<(), &'static str> {
    if current["edition"] != fresh["edition"] || source(current)? != source(fresh)? {
        return Err(STALE);
    }
    let book = rules::parse(source(fresh)?).map_err(|_| BAD_DATA)?;
    if search::needs_interpretation(question)
        || !search::candidates(&book, question)
            .iter()
            .any(|a| a.key == selection.key)
    {
        return Err(search::NOT_FOUND);
    }
    Ok(())
}

impl Scope<'_> {
    async fn rulebook(&self) -> Result<Value, &'static str> {
        let mut data: Value = fetch(
            self.server
                .get("rules", &self.token)
                .query(&[("term_id", self.term)]),
        )
        .await?;
        Ok(data["current"].take())
    }

    pub(super) async fn find_rule(
        &self,
        window: &tauri::Window,
        question: &str,
    ) -> Result<Value, &'static str> {
        if self.room.is_some() || search::needs_interpretation(question) {
            return Err(UNAVAILABLE);
        }
        if self.usage().await?["local_ai"] != true {
            return Err(NO_LOCAL);
        }
        let current = self.rulebook().await?;
        let book = rules::parse(source(&current)?).map_err(|_| BAD_DATA)?;
        if search::candidates(&book, question).is_empty() {
            return Err(search::NOT_FOUND);
        }
        let request = lookup::request(&book, question).map_err(|_| NO_LOCAL)?;
        let model = crate::local_ai::read_model(
            &window
                .app_handle()
                .path()
                .app_config_dir()
                .map_err(|_| NO_LOCAL)?
                .join("local-model.json"),
        )?;
        let engine = Ollama::new(model).map_err(|_| NO_LOCAL)?;
        let mut stream = engine.stream(request).await.map_err(|_| NO_LOCAL)?;
        let text = match stream.next().await {
            Some(Ok(Event::Text(s))) => s,
            _ => return Err(search::NOT_FOUND),
        };
        if !matches!(stream.next().await, Some(Ok(Event::Finished(_)))) {
            return Err(search::NOT_FOUND);
        }
        let selected: lookup::Selection =
            serde_json::from_str(&text).map_err(|_| search::NOT_FOUND)?;
        let fresh = self.rulebook().await?;
        verify(&current, &fresh, question, &selected)?;
        let usage = self.usage().await?;
        if usage["local_ai"] != true {
            return Err(NO_LOCAL);
        }
        Ok(
            json!({"provider":"ollama","model":model.tag(),"edition":current["edition"],
            "key":selected.key,"summary":selected.summary,"usage":usage}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_must_come_from_the_same_query_and_edition() {
        let a = json!({"edition":0});
        let b = json!({"edition":1,"source":rules::DRAFT});
        let answer = lookup::Selection {
            key: "bylaw-19".into(),
            summary: "2명이 함께 보고".into(),
        };
        assert_eq!(verify(&a, &a, "세칙 제19조", &answer), Ok(()));
        assert_eq!(verify(&b, &b, "세칙 제19조", &answer), Ok(()));
        assert_eq!(verify(&a, &b, "세칙 제19조", &answer), Err(STALE));
        assert_eq!(
            verify(&b, &b, "세칙 제20조", &answer),
            Err(search::NOT_FOUND)
        );
        assert_eq!(
            verify(&a, &a, "세칙 제19조를 적용하나요?", &answer),
            Err(search::NOT_FOUND)
        );
        assert!(source(&json!({"edition":2})).is_err());
    }
}

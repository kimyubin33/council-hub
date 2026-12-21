use super::*;
use core_types::MeetingId;

const STALE: &str = "회의 상태가 바뀌었습니다. 회의록 작성 창을 다시 열어 주세요.";

impl Scope<'_> {
    pub(super) async fn structured<T: serde::de::DeserializeOwned>(
        &self,
        route: &str,
        body: Value,
    ) -> Result<T, &'static str> {
        if !matches!(
            body["provider"].as_str(),
            Some("openai" | "anthropic" | "google")
        ) {
            return Err(UNAVAILABLE);
        }
        let response = self
            .post(route)
            .header("idempotency-key", AiRequestId::generate().to_string())
            .timeout(Duration::from_secs(180))
            .json(&body)
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if route == "minutes" && response.status() == StatusCode::CONFLICT {
            return Err(STALE);
        }
        if response.status() != StatusCode::OK {
            return Err(failure(response).await);
        }
        decode(response).await
    }

    pub(super) async fn interpret(
        &self,
        provider: &str,
        question: &str,
    ) -> Result<Value, &'static str> {
        if self.room.is_some() {
            return Err(UNAVAILABLE);
        }
        let mut reply: Value = self
            .structured(
                "interpret",
                json!({"provider":provider,"question":question}),
            )
            .await?;
        if reply["provider"] != provider {
            return Err(INCOMPLETE);
        }
        citations(&reply)?;
        reply["usage"] = self.usage().await?;
        Ok(reply)
    }

    pub(super) async fn minutes(
        &self,
        provider: &str,
        id: MeetingId,
        revision: i32,
    ) -> Result<Value, &'static str> {
        let room = self.room.ok_or(UNAVAILABLE)?;
        let reply: Value = self
            .structured(
                "minutes",
                json!({"provider":provider,"meeting_id":id,"revision":revision}),
            )
            .await?;
        if reply["provider"] != provider
            || reply["meeting_id"] != json!(id)
            || reply["revision"] != revision
        {
            return Err(INCOMPLETE);
        }
        let data: Value = fetch(
            self.server
                .get(&format!("meetings/{id}"), &self.token)
                .query(&[("term_id", self.term)]),
        )
        .await?;
        if data["room_id"] != json!(room) {
            return Err(REVOKED);
        }
        validate_minutes(&reply, &data["meeting"])?;
        Ok(reply)
    }
}

fn field(v: &Value) -> Result<(), &'static str> {
    let text = v.as_str().ok_or(INCOMPLETE)?;
    if mentions_amount(text) {
        return Err(AMOUNT);
    }
    Ok(())
}
fn citations(v: &Value) -> Result<(), &'static str> {
    let rows = v["citations"].as_array().ok_or(INCOMPLETE)?;
    if !(1..=3).contains(&rows.len())
        || rows.iter().any(|r| {
            ["title", "document", "body"]
                .iter()
                .any(|k| r[*k].as_str().is_none_or(|s| s.trim().is_empty()))
        })
    {
        return Err(INCOMPLETE);
    }
    field(&v["text"])
}
fn validate_minutes(v: &Value, m: &Value) -> Result<(), &'static str> {
    if m["id"] != v["meeting_id"]
        || m["revision"] != v["revision"]
        || m["host"] != true
        || m["attending"] != true
        || m["phase"] != "draft"
    {
        return Err(STALE);
    }
    let notes = v["notes"].as_array().ok_or(INCOMPLETE)?;
    let tasks = v["tasks"].as_array().ok_or(INCOMPLETE)?;
    if notes.is_empty()
        || notes.len() != m["agenda"].as_array().ok_or(INCOMPLETE)?.len()
        || tasks.len() > 40
    {
        return Err(INCOMPLETE);
    }
    for n in notes {
        field(&n["discussion"])?;
        field(&n["decision"])?;
    }
    for task in tasks {
        field(&task["title"])?;
        if !task["owner"].is_null()
            && !m["members"]
                .as_array()
                .ok_or(INCOMPLETE)?
                .iter()
                .any(|p| p["attended"] == true && p["id"] == task["owner"])
        {
            return Err(STALE);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_show_stale_minutes_or_unreferenced_explanations() {
        let mut m = json!({"id":"a","revision":3,"host":true,"phase":"draft","attending":true,
            "agenda":["준비"],"members":[{"id":"p","attended":true}]});
        let v = json!({"meeting_id":"a","revision":3,"notes":[{"discussion":"논의","decision":"결정"}],"tasks":[{"title":"준비","owner":"p"}]});
        assert_eq!(validate_minutes(&v, &m), Ok(()));
        m["members"][0]["attended"] = json!(false);
        assert_eq!(validate_minutes(&v, &m), Err(STALE));
        m["phase"] = json!("review");
        assert_eq!(validate_minutes(&v, &m), Err(STALE));
        assert!(citations(&json!({"text":"금액","citations":[]})).is_err());
        assert_eq!(
            citations(
                &json!({"text":"금액 1000원","citations":[{"title":"t","document":"d","body":"b"}]})
            ),
            Err(AMOUNT)
        );
    }
}

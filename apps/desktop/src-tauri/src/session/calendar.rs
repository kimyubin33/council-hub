use super::*;
use core_types::EventId;
use reqwest::Method;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CalendarCall {
    Month {
        month: String,
    },
    Save {
        id: Option<EventId>,
        body: Value,
        key: String,
    },
    Delete {
        id: EventId,
        body: Value,
        key: String,
    },
    Reminders,
    Read {
        body: Value,
    },
    Export,
    Issue,
    Revoke,
}
impl CalendarCall {
    fn build(&self, s: &Server, token: &str, term: TermId) -> Result<RequestBuilder, &'static str> {
        use CalendarCall::*;
        let (method, path) = match self {
            Month { month } => {
                if month.len() != 7
                    || !month.as_bytes().iter().enumerate().all(|(n, c)| {
                        if n == 4 {
                            *c == b'-'
                        } else {
                            c.is_ascii_digit()
                        }
                    })
                {
                    return Err(BAD_DATA);
                }
                return Ok(s
                    .get("events", token)
                    .query(&[("term_id", term)])
                    .query(&[("month", month)]));
            }
            Save { id: None, .. } => (Method::POST, "events".to_owned()),
            Save { id: Some(id), .. } => (Method::PATCH, format!("events/{id}")),
            Delete { id, .. } => (Method::DELETE, format!("events/{id}")),
            Reminders => (Method::GET, "event-reminders".to_owned()),
            Read { .. } => (Method::POST, "event-reminders".to_owned()),
            Export => (Method::GET, "calendar/export".to_owned()),
            Issue => (Method::POST, "calendar/subscription".to_owned()),
            Revoke => (Method::DELETE, "calendar/subscription".to_owned()),
        };
        let req = s
            .http
            .request(method, format!("{}/{path}", s.root))
            .query(&[("term_id", term)])
            .bearer_auth(token);
        Ok(match self {
            Save { body, key, .. } | Delete { body, key, .. } => {
                if key.len() != 32
                    || !key.bytes().all(|c| c.is_ascii_hexdigit())
                    || !body.is_object()
                {
                    return Err(BAD_DATA);
                }
                req.header("Idempotency-Key", key).json(body)
            }
            Read { body } => req.json(body),
            _ => req,
        })
    }
}
#[tauri::command]
pub async fn calendar(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    request: CalendarCall,
) -> Result<Value, &'static str> {
    let s = login.server.as_ref().ok_or(EXPIRED)?;
    let (token, channel) = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        (state.token.clone().ok_or(EXPIRED)?, state.channel()?)
    };
    let res = channel
        .request(
            request.build(s, &token, term_id)?,
            matches!(
                request,
                CalendarCall::Month { .. } | CalendarCall::Reminders
            ),
        )
        .await?;
    let data: Value = match res.status() {
        StatusCode::OK => res.json().await.map_err(|_| BAD_DATA)?,
        StatusCode::UNAUTHORIZED => return Err(EXPIRED),
        StatusCode::FORBIDDEN => return Err(REVOKED),
        StatusCode::CONFLICT | StatusCode::NOT_FOUND => return Err("CALENDAR_CONFLICT"),
        StatusCode::BAD_REQUEST => return Err("CALENDAR_INVALID"),
        _ => return Err(NETWORK),
    };
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_ref() != Some(&token) {
        return Err(REVOKED);
    }
    if matches!(request, CalendarCall::Issue) {
        let value = data["token"]
            .as_str()
            .filter(|t| {
                t.len() == 43
                    && t.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            })
            .ok_or(BAD_DATA)?;
        return Ok(json!({"url":format!("{}/calendar.ics?token={value}",s.root)}));
    }
    Ok(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_changes_are_scoped_and_retryable() -> Result<(), &'static str> {
        let s = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let term = TermId::generate();
        let id = EventId::generate();
        let action = CalendarCall::Save {
            id: Some(id),
            key: "a".repeat(32),
            body: json!({"revision":4}),
        };
        let r = action
            .build(&s, "test", term)?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(r.method(), Method::PATCH);
        assert_eq!(r.url().path(), format!("/api/v1/events/{id}"));
        assert_eq!(r.url().query(), Some(format!("term_id={term}").as_str()));
        assert_eq!(r.headers()["idempotency-key"], "a".repeat(32));
        assert!(
            CalendarCall::Month {
                month: "../me".into()
            }
            .build(&s, "test", term)
            .is_err()
        );
        Ok(())
    }
}

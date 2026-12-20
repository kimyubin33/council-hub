use super::*;
use core_types::{MeetingId, MessageId, RoomId, VoteId};
use reqwest::Method;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatCall {
    Meetings {
        id: Option<MeetingId>,
    },
    Meeting {
        id: Option<MeetingId>,
        vote: Option<VoteId>,
        op: String,
        body: Value,
        key: String,
    },
    Unread,
    Page {
        before: Option<i64>,
        q: Option<String>,
        thread: Option<MessageId>,
    },
    Options,
    Send {
        key: String,
        body: Value,
    },
    Edit {
        id: MessageId,
        key: String,
        body: Value,
    },
    Delete {
        id: MessageId,
        key: String,
        body: Value,
    },
    Seen {
        id: MessageId,
    },
    Like {
        id: MessageId,
        active: bool,
    },
}

impl ChatCall {
    fn build(
        &self,
        s: &Server,
        term: TermId,
        room: Option<RoomId>,
        token: &str,
    ) -> Result<RequestBuilder, &'static str> {
        use ChatCall::*;
        if matches!(self, Unread) {
            return Ok(s.get("conversations", token).query(&[("term_id", term)]));
        }
        let room = room.ok_or(BAD_DATA)?;
        let (method, path) = match self {
            Meetings { id } => (
                Method::GET,
                id.map_or_else(
                    || format!("rooms/{room}/meetings"),
                    |id| format!("meetings/{id}"),
                ),
            ),
            Meeting { id, vote, op, .. } => (
                Method::POST,
                match (*id, *vote, op.as_str()) {
                    (None, None, "create") => format!("rooms/{room}/meetings"),
                    (Some(id), None, "next") => format!("meetings/{id}/agenda/next"),
                    (
                        Some(id),
                        None,
                        "join" | "presence" | "start" | "cancel" | "votes" | "end" | "minutes"
                        | "confirm" | "opinions" | "collect",
                    ) => format!("meetings/{id}/{op}"),
                    (None, Some(id), "ballots" | "close" | "decide") => format!("votes/{id}/{op}"),
                    _ => return Err(BAD_DATA),
                },
            ),
            Unread => return Err(BAD_DATA),
            Page { .. } => (Method::GET, format!("rooms/{room}/messages")),
            Options => (Method::GET, format!("rooms/{room}/chat-options")),
            Send { .. } => (Method::POST, format!("rooms/{room}/messages")),
            Edit { id, .. } => (Method::PATCH, format!("messages/{id}")),
            Delete { id, .. } => (Method::DELETE, format!("messages/{id}")),
            Seen { id } => (Method::PUT, format!("messages/{id}/read")),
            Like { id, .. } => (Method::PUT, format!("messages/{id}/like")),
        };
        let req = s
            .http
            .request(method, format!("{}/{path}", s.root))
            .bearer_auth(token)
            .query(&[("term_id", term)]);
        Ok(match self {
            Page { before, q, thread } => req
                .query(&[("before_seq", before)])
                .query(&[("q", q)])
                .query(&[("thread_id", thread)]),
            Meeting { key, body, .. }
            | Send { key, body }
            | Edit { key, body, .. }
            | Delete { key, body, .. } => {
                if !body.is_object()
                    || key.len() != 32
                    || !key.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(BAD_DATA);
                }
                req.header("Idempotency-Key", key).json(body)
            }
            Like { active, .. } => req.json(&json!({"active":active})),
            _ => req,
        })
    }
}

#[tauri::command]
pub async fn room_chat(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    room_id: Option<RoomId>,
    request: ChatCall,
) -> Result<Value, &'static str> {
    let s = login.server.as_ref().ok_or(EXPIRED)?;
    let (token, channel) = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        (state.token.clone().ok_or(EXPIRED)?, state.channel()?)
    };
    let response = channel
        .request(
            request.build(s, term_id, room_id, &token)?,
            matches!(
                request,
                ChatCall::Page { .. }
                    | ChatCall::Meetings { .. }
                    | ChatCall::Unread
                    | ChatCall::Options
            ),
        )
        .await?;
    let data: Value = match response.status() {
        StatusCode::OK => response.json().await.map_err(|_| BAD_DATA)?,
        StatusCode::UNAUTHORIZED => return Err(EXPIRED),
        StatusCode::FORBIDDEN => return Err(REVOKED),
        StatusCode::NOT_FOUND => return Err("CHAT_MISSING"),
        StatusCode::CONFLICT => return Err("CHAT_CONFLICT"),
        StatusCode::BAD_REQUEST => return Err("CHAT_INVALID"),
        _ => return Err(NETWORK),
    };
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_ref() != Some(&token) {
        return Err(REVOKED);
    }
    if matches!(request, ChatCall::Unread) {
        if !data["rooms"].is_array() {
            return Err(BAD_DATA);
        }
    } else if data["room_id"] != json!(room_id) {
        return Err(BAD_DATA);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meeting_actions_have_fixed_paths_and_id_types() -> Result<(), &'static str> {
        let s = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let room = Some(RoomId::generate());
        let term = TermId::generate();
        let vote = VoteId::generate();
        let call = |op: &str| ChatCall::Meeting {
            id: None,
            vote: Some(vote),
            op: op.into(),
            key: "c".repeat(32),
            body: json!({"choice":0}),
        };
        let req = call("ballots")
            .build(&s, term, room, "test")?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(req.url().path(), format!("/api/v1/votes/{vote}/ballots"));
        let meeting = MeetingId::generate();
        for op in ["collect", "opinions"] {
            let meeting_request = ChatCall::Meeting {
                id: Some(meeting),
                vote: None,
                op: op.into(),
                body: json!({"revision":2}),
                key: "b".repeat(32),
            }
            .build(&s, term, room, "test")?
            .build()
            .map_err(|_| BAD_DATA)?;
            assert_eq!(
                meeting_request.url().path(),
                format!("/api/v1/meetings/{meeting}/{op}")
            );
            assert!(call(op).build(&s, term, room, "test").is_err());
        }
        for invalid in ["../end", "start", "ballots?foo=1"] {
            assert!(call(invalid).build(&s, term, room, "test").is_err());
        }
        Ok(())
    }
    #[test]
    fn conversation_paths_and_retry_keys_are_scoped() -> Result<(), &'static str> {
        let server = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let term = TermId::generate();
        let room = RoomId::generate();
        let page = ChatCall::Page {
            before: Some(52),
            q: Some("a&x=5".into()),
            thread: None,
        };
        let req = page
            .build(&server, term, Some(room), "test")?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(req.url().path(), format!("/api/v1/rooms/{room}/messages"));
        assert_eq!(
            req.url().query(),
            Some(format!("term_id={term}&before_seq=52&q=a%26x%3D5").as_str())
        );
        assert!(page.build(&server, term, None, "test").is_err());
        let send = ChatCall::Send {
            body: json!({"body":"a"}),
            key: "bad".into(),
        };
        assert!(send.build(&server, term, Some(room), "test").is_err());
        Ok(())
    }
}

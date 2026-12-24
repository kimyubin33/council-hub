use super::*;
use core_types::{DepartmentId, InviteId, Role, SessionId, TaskId};
use reqwest::Method;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum HubCall {
    Home,
    Ack {
        key: String,
    },
    Invites,
    JoinInbox,
    JoinDecision {
        id: core_types::JoinRequestId,
        key: String,
        body: Value,
    },
    Invite {
        email: String,
        role: Role,
        department_id: Option<DepartmentId>,
    },
    Authorize {
        id: InviteId,
    },
    Tasks,
    Council,
    Rules,
    RuleAction {
        key: String,
        body: Value,
    },
    CouncilAction {
        key: String,
        body: Value,
    },
    Weekly {
        key: String,
        body: Value,
    },
    Exams {
        body: Value,
        key: String,
    },
    Save {
        id: Option<TaskId>,
        body: Value,
        key: String,
    },
    Find {
        q: String,
    },
    Profile,
    Preferences {
        body: Value,
    },
    Devices,
    Revoke {
        id: SessionId,
    },
    Security {
        body: Value,
    },
    Audit {
        q: Option<String>,
        from: Option<String>,
        to: Option<String>,
        before_seq: Option<i64>,
    },
}
impl HubCall {
    fn build(&self, s: &Server, token: &str, term: TermId) -> Result<RequestBuilder, &'static str> {
        use HubCall::*;
        if cfg!(target_os = "android")
            && matches!(
                self,
                Invite { .. }
                    | Authorize { .. }
                    | RuleAction { .. }
                    | JoinInbox
                    | JoinDecision { .. }
            )
        {
            return Err("이 작업은 데스크톱에서 진행하세요.");
        }
        let (method, path) = match self {
            Home => (Method::GET, "hub".to_owned()),
            JoinInbox=>(Method::GET,"join-requests".to_owned()),
            JoinDecision{id,..}=>(Method::POST,format!("join-requests/{id}/decision")),
            Ack{..}=>(Method::PUT,"hub/read".to_owned()),
            Invites=>return Ok(s.get("invites",token)),
            Invite{email,role,department_id}=>return Ok(s.http.post(format!("{}/invites",s.root)).bearer_auth(token)
                .json(&json!({"term_id":term,"email":email,"role":role,"department_id":department_id}))),
            Authorize{id}=>return Ok(s.http.post(format!("{}/invites/{id}/approve",s.root)).bearer_auth(token)),
            Tasks => (Method::GET, "tasks".to_owned()),
            Council => (Method::GET,"council".to_owned()),
            Rules => (Method::GET,"rules".to_owned()),
            RuleAction{..}=>(Method::POST,"rules".to_owned()),
            CouncilAction{..}=>(Method::POST,"council".to_owned()),
            Weekly{..}=>(Method::PUT,"weekly".to_owned()),
            Exams { .. } => (Method::PUT, "tasks".to_owned()),
            Save { id: None, .. } => (Method::POST, "tasks".to_owned()),
            Save { id: Some(id), .. } => (Method::PATCH, format!("tasks/{id}")),
            Find { .. } => (Method::GET, "find".to_owned()),
            Profile => (Method::GET, "preferences".to_owned()),
            Preferences { .. } => (Method::PUT, "preferences".to_owned()),
            Devices => return Ok(s.get("sessions", token)),
            Revoke { id } => {
                return Ok(s
                    .http
                    .delete(format!("{}/sessions/{id}", s.root))
                    .bearer_auth(token));
            }
            Security { body } => {
                return Ok(s
                    .http
                    .post(format!("{}/auth/security", s.root))
                    .bearer_auth(token)
                    .json(body));
            }
            Audit { .. } => (Method::GET, "audit-log/changes".to_owned()),
        };
        let req = s
            .http
            .request(method, format!("{}/{path}", s.root))
            .query(&[("term_id", term)])
            .bearer_auth(token);
        Ok(match self {
            Save { key, body, .. }
            | JoinDecision { key, body, .. }
            | Exams { key, body }
            | Weekly { key, body }
            | CouncilAction { key, body }
            | RuleAction { key, body }
                if key.len() == 32
                    && key.bytes().all(|c| c.is_ascii_hexdigit())
                    && body.is_object() =>
            {
                req.header("Idempotency-Key", key).json(body)
            }
            Save { .. }
            | JoinDecision { .. }
            | Exams { .. }
            | Weekly { .. }
            | CouncilAction { .. }
            | RuleAction { .. } => {
                return Err(BAD_DATA);
            }
            Find { q } => req.query(&[("q", q)]),
            Preferences { body } => req.json(body),
            Ack { key } => req.json(&json!({"key":key})),
            Audit {
                q,
                from,
                to,
                before_seq,
            } => req
                .query(&[("q", q), ("from", from), ("to", to)])
                .query(&[("before_seq", before_seq)]),
            _ => req,
        })
    }
}
#[tauri::command]
pub async fn hub(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    request: HubCall,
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
                HubCall::Home | HubCall::Tasks | HubCall::Find { .. }
            ),
        )
        .await?;
    let data: Value = match res.status() {
        StatusCode::OK => res.json().await.map_err(|_| BAD_DATA)?,
        StatusCode::UNAUTHORIZED if matches!(request, HubCall::Security { .. }) => {
            return Err("SECURITY_FAILED");
        }
        StatusCode::UNAUTHORIZED => return Err(EXPIRED),
        StatusCode::FORBIDDEN
            if matches!(request, HubCall::JoinDecision { .. } | HubCall::JoinInbox) =>
        {
            return Err("JOIN_DENIED");
        }
        StatusCode::FORBIDDEN => return Err(REVOKED),
        StatusCode::CONFLICT | StatusCode::NOT_FOUND => return Err("HUB_CONFLICT"),
        StatusCode::BAD_REQUEST => return Err("HUB_INVALID"),
        _ => return Err(NETWORK),
    };
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_ref() != Some(&token) {
        return Err(REVOKED);
    }
    let mut data = data;
    if matches!(request, HubCall::Profile) && data["admin"].is_object() {
        data["admin"]["server"] = json!(s.root.trim_end_matches("/api/v1"));
    }
    Ok(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_proposals_are_scoped_and_keyed() -> Result<(), &'static str> {
        let s = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let t = TermId::generate();
        let command = |key: String| HubCall::RuleAction {
            key,
            body: json!({"op":"sign"}),
        };
        assert!(command("".into()).build(&s, "test", t).is_err());
        let req = command("b".repeat(32))
            .build(&s, "test", t)?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(req.method(), Method::POST);
        assert_eq!(req.url().path(), "/api/v1/rules");
        assert_eq!(req.url().query(), Some(format!("term_id={t}").as_str()));
        assert!(req.headers().contains_key("Idempotency-Key"));
        Ok(())
    }
    #[test]
    fn council_writes_are_term_scoped_and_keyed() -> Result<(), &'static str> {
        let s = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let term = TermId::generate();
        let board = HubCall::Council
            .build(&s, "test", term)?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(board.method(), Method::GET);
        let request = |key: String| HubCall::CouncilAction {
            key,
            body: json!({"op":"request"}),
        };
        assert!(request("invalid".into()).build(&s, "test", term).is_err());
        let change = request("a".repeat(32))
            .build(&s, "test", term)?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(change.url(), board.url());
        assert_eq!(change.url().path(), "/api/v1/council");
        assert_eq!(
            change.url().query(),
            Some(format!("term_id={term}").as_str())
        );
        assert_eq!(change.method(), Method::POST);
        assert!(change.headers().contains_key("Idempotency-Key"));
        Ok(())
    }
    #[test]
    fn scoped_search_filters_and_weekly_requests() -> Result<(), &'static str> {
        let s = Server {
            root: "https://example.test/api/v1".into(),
            org: OrgId::generate(),
            http: Client::new(),
        };
        let term = TermId::generate();
        let weekly = |key: String| HubCall::Weekly {
            key,
            body: json!({"op":"check","revision":0}),
        };
        assert!(weekly(String::new()).build(&s, "test", term).is_err());
        let req = weekly("c".repeat(32))
            .build(&s, "test", term)?
            .build()
            .map_err(|_| BAD_DATA)?;
        assert_eq!(req.method(), Method::PUT);
        assert_eq!(req.url().path(), "/api/v1/weekly");
        assert_eq!(req.url().query(), Some(format!("term_id={term}").as_str()));
        assert_eq!(
            req.headers().get("Idempotency-Key").ok_or(BAD_DATA)?,
            "c".repeat(32).as_str()
        );
        let r = HubCall::Find {
            q: "#부서&term_id=x".into(),
        }
        .build(&s, "test", term)?
        .build()
        .map_err(|_| BAD_DATA)?;
        assert_eq!(r.url().query_pairs().count(), 2);
        assert_eq!(
            r.url().query_pairs().last().ok_or(BAD_DATA)?.1,
            "#부서&term_id=x"
        );
        assert!(
            HubCall::Save {
                id: None,
                body: json!({}),
                key: "".into()
            }
            .build(&s, "test", term)
            .is_err()
        );
        Ok(())
    }
}

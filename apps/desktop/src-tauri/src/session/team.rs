//! Keep the registration bearer and authenticator URI inside the native host.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Apply {
        name: String,
        department_id: core_types::DepartmentId,
        consent_version: String,
        consent: bool,
    },
    Mine,
    Cancel {
        id: core_types::JoinRequestId,
    },
    Finish {
        code: Option<String>,
    },
}
impl Request {
    pub(super) fn build(self, s: &Server, token: &str) -> RequestBuilder {
        let post = |path: &str| s.http.post(format!("{}/{path}", s.root)).bearer_auth(token);
        match self{
            Self::Apply{name,department_id,consent_version,consent}=>post("join-requests").json(&json!({
                "name":name,"department_id":department_id,"consent_version":consent_version,"consent":consent})),
            Self::Mine=>s.get("join-requests/mine",token),
            Self::Cancel{id}=>post(&format!("join-requests/{id}/cancel")),
            Self::Finish{code}=>post("enrollment/finish").json(&json!({"code":code})),
        }
    }
}

pub(super) async fn send(req: RequestBuilder) -> Result<Value, &'static str> {
    let res = req.send().await.map_err(|_| NETWORK)?;
    match res.status() {
        StatusCode::OK => res.json().await.map_err(|_| BAD_DATA),
        StatusCode::UNAUTHORIZED => Err("TEAM_EXPIRED"),
        StatusCode::FORBIDDEN => Err("신청 상태 또는 임기 권한이 변경됐습니다. 다시 로그인하세요."),
        StatusCode::CONFLICT => Err("신청이 이미 처리됐습니다. 상태를 새로고침하세요."),
        StatusCode::BAD_REQUEST => Err("신청 정보와 인증번호를 확인하세요."),
        _ => Err(NETWORK),
    }
}

pub(super) fn screen(state: &mut Credentials, mut reply: Value) -> Result<Value, &'static str> {
    if let Some(ticket) = reply["enrollment"].as_str() {
        state.team = Some(ticket.to_owned());
    }
    if state.team.is_none() {
        return Err(EXPIRED);
    }
    let obj = reply.as_object_mut().ok_or(BAD_DATA)?;
    obj.remove("enrollment");
    if let Some(uri) = obj.remove("uri") {
        obj.insert(
            "setup_key".into(),
            json!(google::setup_key(uri.as_str().ok_or(BAD_DATA)?)?),
        );
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_bearer_and_uri_never_reach_ui() -> Result<(), &'static str> {
        let mut s = Credentials::default();
        let v = screen(
            &mut s,
            json!({"team":true,"enrollment":"fixture","state":"pending"}),
        )?;
        assert_eq!(s.team.as_deref(), Some("fixture"));
        assert!(v.get("enrollment").is_none());
        let v = screen(
            &mut s,
            json!({"team":true,"uri":format!("otpauth://totp/demo?secret={}","A".repeat(32))}),
        )?;
        assert!(v.get("uri").is_none());
        assert_eq!(v["setup_key"], "A".repeat(32));
        Ok(())
    }
}

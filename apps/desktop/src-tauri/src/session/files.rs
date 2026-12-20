use super::*;
use core_types::{FileId, FileVersionId, RoomId};
use reqwest::Method;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileCall {
    List {},
    Detail {
        id: FileId,
    },
    Download {
        id: FileId,
        version: FileVersionId,
    },
    Upload {
        body: Value,
        key: String,
    },
    Folder {
        body: Value,
        key: String,
    },
    Trash {
        id: FileId,
        body: Value,
        key: String,
    },
    Restore {
        id: FileId,
        body: Value,
        key: String,
    },
    Link {
        id: FileId,
        body: Value,
        key: String,
    },
}
impl FileCall {
    fn request(
        &self,
        server: &Server,
        term: TermId,
        room: RoomId,
        token: &str,
    ) -> Result<RequestBuilder, &'static str> {
        use FileCall::*;
        let (verb, path, write) = match self {
            List {} => (Method::GET, format!("rooms/{room}/files"), None),
            Detail { id } => (Method::GET, format!("files/{id}/versions"), None),
            Download { id, version } => {
                (Method::GET, format!("files/{id}/versions/{version}"), None)
            }
            Upload { body, key } => (
                Method::POST,
                format!("rooms/{room}/files"),
                Some((body, key)),
            ),
            Folder { body, key } => (
                Method::POST,
                format!("rooms/{room}/folders"),
                Some((body, key)),
            ),
            Trash { id, body, key } => (Method::DELETE, format!("files/{id}"), Some((body, key))),
            Restore { id, body, key } => (
                Method::POST,
                format!("files/{id}/restore"),
                Some((body, key)),
            ),
            Link { id, body, key } => {
                (Method::POST, format!("files/{id}/links"), Some((body, key)))
            }
        };
        let mut request = server
            .http
            .request(verb, format!("{}/{path}", server.root))
            .bearer_auth(token)
            .query(&[("term_id", term)])
            .timeout(Duration::from_secs(120));
        if let Some((body, key)) = write {
            if !body.is_object() || key.len() != 32 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(BAD_DATA);
            }
            request = request.header("Idempotency-Key", key).json(body);
        }
        Ok(request)
    }
}

#[tauri::command]
pub async fn room_files(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    room_id: RoomId,
    request: FileCall,
) -> Result<Value, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let state = login.session.lock().await;
    if state.term != Some(term_id) {
        return Err(REVOKED);
    }
    let response = state
        .channel()?
        .request(
            request.request(
                server,
                term_id,
                room_id,
                state.token.as_deref().ok_or(EXPIRED)?,
            )?,
            matches!(request, FileCall::List {} | FileCall::Detail { .. }),
        )
        .await?;
    match response.status() {
        StatusCode::OK => {
            let data: Value = response.json().await.map_err(|_| BAD_DATA)?;
            if data["room_id"] != json!(room_id) {
                return Err(BAD_DATA);
            }
            let valid = match request {
                FileCall::List {} => data["files"].is_array() && data["trash"].is_array(),
                FileCall::Detail { id } => data["id"] == json!(id) && data["versions"].is_array(),
                FileCall::Download { id, version } => {
                    data["id"] == json!(id)
                        && data["version_id"] == json!(version)
                        && data["data"].is_string()
                }
                _ => data["revision"].is_number() && data["id"].is_string(),
            };
            if valid { Ok(data) } else { Err(BAD_DATA) }
        }
        StatusCode::UNAUTHORIZED => Err(EXPIRED),
        StatusCode::FORBIDDEN => Err(REVOKED),
        StatusCode::NOT_FOUND => Err("FILE_MISSING"),
        StatusCode::CONFLICT => Err("FILE_CONFLICT"),
        StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE => Err("FILE_INVALID"),
        _ => Err(NETWORK),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_use_typed_paths_and_exact_write_keys() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let (term, room, id, version) = (
            TermId::generate(),
            RoomId::generate(),
            FileId::generate(),
            FileVersionId::generate(),
        );
        let build = |data| {
            serde_json::from_value::<FileCall>(data)
                .map_err(|_| BAD_DATA)?
                .request(&server, term, room, "fixture")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let get = build(json!({"action":"download","id":id,"version":version}))?;
        assert_eq!(
            get.url().path(),
            format!("/api/v1/files/{id}/versions/{version}")
        );
        assert!(!get.headers().contains_key("idempotency-key"));
        let key = "ab".repeat(16);
        let del = build(json!({"action":"trash","id":id,"body":{"revision":1},"key":key}))?;
        assert_eq!(del.method(), Method::DELETE);
        assert_eq!(del.headers()["idempotency-key"], key);
        assert!(build(json!({"action":"folder","body":{}})).is_err());
        assert!(build(json!({"action":"detail","id":"../auth"})).is_err());
        assert!(build(json!({"action":"list","url":"http://localhost"})).is_err());
        Ok(())
    }
}

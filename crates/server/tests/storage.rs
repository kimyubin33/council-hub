use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::IntoResponse,
};
use server::storage::FileStore;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

async fn roundtrip(store: FileStore, org: Uuid, id: Uuid) {
    let data = Bytes::from_static(b"meeting notes");
    let len = data.len() as i64;
    assert!(store.backend.put(org, id, data.clone()).await.is_ok());
    assert_eq!(store.backend.get(org, id, len).await.ok(), Some(data));
    assert!(store.backend.get(org, id, len + 1).await.is_err());
    assert!(store.backend.get(Uuid::now_v7(), id, len).await.is_err());
    assert!(store.backend.remove(org, id).await.is_ok());
    assert!(store.backend.get(org, id, len).await.is_err());
    assert!(store.backend.remove(org, id).await.is_ok());
}

#[tokio::test]
async fn local_storage_uses_only_generated_ids() -> Result {
    let (org, id) = (Uuid::now_v7(), Uuid::now_v7());
    let dir = std::env::temp_dir().join(format!("council-files-{id}"));
    std::fs::create_dir(&dir)?;
    roundtrip(FileStore::local(&dir)?, org, id).await;
    let folder = dir.join("council").join(org.to_string());
    for path in [folder, dir.join("council"), dir] {
        if path.exists() {
            std::fs::remove_dir(path)?
        }
    }
    Ok(())
}

#[tokio::test]
async fn s3_uses_signed_private_bucket_requests() -> Result {
    let (org, id) = (Uuid::now_v7(), Uuid::now_v7());
    let data = Arc::new(Mutex::new(None::<Bytes>));
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let data = data.clone();
            async move {
                if !headers
                    .get("authorization")
                    .is_some_and(|v| v.as_bytes().starts_with(b"AWS4-HMAC-SHA256 "))
                {
                    return StatusCode::FORBIDDEN.into_response();
                }
                if uri.path() != format!("/private/council/{org}/{id}") {
                    return StatusCode::NOT_FOUND.into_response();
                }
                let mut slot = data.lock().await;
                match method {
                    Method::PUT => {
                        *slot = Some(body);
                        ([("etag", "\"object\"")], "").into_response()
                    }
                    Method::GET if slot.is_some() => (
                        [
                            ("etag", "\"object\""),
                            ("last-modified", "Thu, 01 Jan 2026 00:00:00 GMT"),
                        ],
                        slot.clone().unwrap_or_default(),
                    )
                        .into_response(),
                    Method::DELETE => {
                        *slot = None;
                        StatusCode::NO_CONTENT.into_response()
                    }
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }
        },
    );
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}", tcp.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(tcp, app).await });
    let store = FileStore::s3(&endpoint, "private", "test", "example", "fixture")?;
    roundtrip(store, org, id).await;
    server.abort();
    Ok(())
}

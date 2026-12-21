use super::*;
use futures_util::StreamExt;
use server::push::{self, Delivery, Gateway};
use std::sync::Mutex;
use tokio::time::{Duration, timeout};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

impl Fixture {
    pub(super) async fn inbox(&self, token: &str) -> Value {
        self.get(token, &self.collection("notifications"), 200)
            .await
    }
}

pub(super) struct Phone {
    attempts: Mutex<Vec<Uuid>>,
    status: u16,
}
impl Phone {
    pub(super) fn accepting() -> Self {
        Self {
            attempts: Mutex::default(),
            status: 200,
        }
    }
    pub(super) fn received(&self) -> Vec<Uuid> {
        std::mem::take(&mut *self.attempts.lock().unwrap())
    }
}
#[async_trait::async_trait]
impl Gateway for Phone {
    async fn send(&self, token: &str, binding: Uuid) -> Delivery {
        assert!(token.starts_with("virtual-device-"));
        self.attempts.lock().unwrap().push(binding);
        match self.status {
            200 => Delivery::Sent,
            404 => Delivery::Unregistered,
            _ => Delivery::Retry,
        }
    }
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn push_is_session_bound_private_and_retries_only_unread_work() -> Result {
    let mut f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let author = f.sign_in(PLANNING).await;
    let path = f.collection("push-device");
    let token = json!({"token":"virtual-device-01-alpha"});
    assert_eq!(
        f.request("PUT", &path, &chair, token.clone(), 200).await,
        json!({"enabled":false})
    );
    f.app = f.app.clone().layer(axum::Extension(push::Enabled));
    f.request("PUT", &path, "", token.clone(), 401).await;
    f.request("PUT", &path, &chair, json!({"token":"bad"}), 400)
        .await;
    f.request(
        "PUT",
        &path,
        &chair,
        json!({"token":"virtual-device-01-alpha","user_id":Uuid::now_v7()}),
        400,
    )
    .await;
    let first = f.request("PUT", &path, &chair, token.clone(), 200).await;
    assert!(first.get("token").is_none() && first["enabled"] == true);
    assert_eq!(
        first,
        f.request("PUT", &path, &chair, token.clone(), 200).await
    );
    let binding: Uuid = serde_json::from_value(first["binding"].clone())?;
    let mut phone = Phone::accepting();
    push::sweep(&f.pool, &phone).await.unwrap();
    phone.attempts.lock().unwrap().clear();
    f.submit_plan(&author).await;
    let before: String = sqlx::query_scalar(
        "SELECT s.last_used_at::text FROM sessions s JOIN push_devices d ON s.id=d.session_id",
    )
    .fetch_one(&f.pool)
    .await?;
    phone.status = 503;
    push::sweep(&f.pool, &phone).await.unwrap();
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(*phone.attempts.lock().unwrap(), vec![binding]);
    sqlx::query("UPDATE push_devices SET next_attempt=now()")
        .execute(&f.pool)
        .await?;
    phone.status = 200;
    let (a, b) = tokio::join!(push::sweep(&f.pool, &phone), push::sweep(&f.pool, &phone));
    a.unwrap();
    b.unwrap();
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(*phone.attempts.lock().unwrap(), vec![binding, binding]);
    let after: String = sqlx::query_scalar(
        "SELECT s.last_used_at::text FROM sessions s JOIN push_devices d ON s.id=d.session_id",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(before, after);
    let id = f.inbox(&chair).await["notifications"][0]["id"].clone();
    let read = format!("notifications/{}/read?term_id={}", text(&id), f.term());
    f.request("PATCH", &read, &chair, json!({}), 200).await;
    sqlx::query("UPDATE push_devices SET delivered='{}'")
        .execute(&f.pool)
        .await?;
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(phone.attempts.lock().unwrap().len(), 2);
    let rotated = f
        .request(
            "PUT",
            &path,
            &chair,
            json!({"token":"virtual-device-02-beta"}),
            200,
        )
        .await;
    assert_ne!(rotated["binding"], first["binding"]);
    f.submit_plan(&author).await;
    phone.status = 404;
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(phone.attempts.lock().unwrap().len(), 3);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM push_devices")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    f.request("PUT", &path, &chair, token, 200).await;
    sqlx::query(
        "UPDATE sessions SET revoked_at=now() WHERE id IN (SELECT session_id FROM push_devices)",
    )
    .execute(&f.pool)
    .await?;
    push::sweep(&f.pool, &phone).await.unwrap();
    assert_eq!(phone.attempts.lock().unwrap().len(), 3);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn delivery_is_private_and_outcomes_are_terminal() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let author = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let (path, t) = f.submit_plan(&author).await;
    let published: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE kind='requested'")
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(published, 2);
    let notice = f.inbox(&chair).await;
    assert_eq!(notice["unread"], 1);
    let item = &notice["notifications"][0];
    assert_eq!(item["kind"], "requested");
    assert_eq!(item["title"], "학과 행사 계획안");
    assert!(!notice.to_string().contains("12월 19일"));
    let read = f.collection(&format!("notifications/{}/read", text(&item["id"])));
    f.request("PATCH", &read, &other, json!({}), 404).await;
    f.request("PATCH", &read, &vice, json!({}), 404).await;
    for _ in 0..2 {
        f.request("PATCH", &read, &chair, json!({}), 200).await;
    }
    assert_eq!(f.inbox(&chair).await["unread"], 0);
    assert_eq!(f.inbox(&vice).await["unread"], 1);
    assert_eq!(f.inbox(&other).await["notifications"], json!([]));
    let vote = json!({"target":t});
    f.post(&format!("{path}/approve"), &chair, vote.clone(), 200)
        .await;
    assert_eq!(f.inbox(&author).await["unread"], 0);
    let approve = format!("{path}/approve");
    // A lost result notification must also roll back the final signature.
    sqlx::query("ALTER TABLE notifications ADD CONSTRAINT block_result CHECK(kind<>'approved')")
        .execute(&f.pool)
        .await?;
    f.change("POST", &approve, &vice, vote.clone(), "signature", 400)
        .await;
    assert_eq!(f.get(&author, &path, 200).await["status"], "InReview");
    assert_eq!(f.inbox(&vice).await["unread"], 1);
    sqlx::query("ALTER TABLE notifications DROP CONSTRAINT block_result")
        .execute(&f.pool)
        .await?;
    for _ in 0..2 {
        f.change("POST", &approve, &vice, vote.clone(), "signature", 200)
            .await;
    }
    assert_eq!(f.inbox(&vice).await["unread"], 0);
    assert_eq!(
        f.inbox(&author).await["notifications"][0]["kind"],
        "approved"
    );
    let (path, t) = f.submit_plan(&author).await;
    f.post(
        &format!("{path}/reject"),
        &vice,
        json!({"target":t,"reason":"계획서에 비공개 반려 사유를 작성합니다"}),
        200,
    )
    .await;
    let results = f.inbox(&author).await;
    assert_eq!(results["unread"], 2);
    assert_eq!(results["notifications"][0]["kind"], "rejected");
    assert!(!results.to_string().contains("비공개"));
    assert_eq!(f.inbox(&chair).await["unread"], 0);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn scheduler_only_reminds_the_still_eligible_once() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let author = f.sign_in(PLANNING).await;
    let treasurer = f.sign_in(TREASURER).await;
    let (path, t) = f.submit_plan(&author).await;
    let reminders = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notifications WHERE kind='reminder'")
            .fetch_one(&f.pool)
    };
    server::sweep_notifications(&f.pool).await.unwrap();
    assert_eq!(reminders().await?, 0);
    let id = f.inbox(&chair).await["notifications"][0]["id"].clone();
    f.request(
        "PATCH",
        &f.collection(&format!("notifications/{}/read", text(&id))),
        &chair,
        json!({}),
        200,
    )
    .await;
    f.post(&format!("{path}/approve"), &vice, json!({"target":t}), 200)
        .await;
    // Simulate downtime in the disposable schema without a client-controlled clock.
    sqlx::raw_sql(
        "ALTER TABLE approval_rounds DISABLE TRIGGER USER;
        UPDATE approval_rounds SET requested_at=requested_at-259200;
        ALTER TABLE approval_rounds ENABLE TRIGGER USER;",
    )
    .execute(&f.pool)
    .await?;
    let (a, b) = tokio::join!(
        server::sweep_notifications(&f.pool),
        server::sweep_notifications(&f.pool)
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(reminders().await?, 1);
    let inbox = f.inbox(&chair).await;
    assert_eq!(inbox["unread"], 1);
    assert_eq!(inbox["notifications"][0]["kind"], "reminder");
    assert_eq!(f.inbox(&vice).await["unread"], 0);
    let mandate = f
        .post(
            &f.collection("delegations"),
            &chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+600}),
            200,
        )
        .await;
    assert_eq!(f.inbox(&chair).await["unread"], 0);
    assert_eq!(
        f.inbox(&treasurer).await["notifications"][0]["kind"],
        "reminder"
    );
    f.post(
        &format!("delegations/{}/end", text(&mandate["id"])),
        &chair,
        json!({}),
        200,
    )
    .await;
    assert_eq!(f.inbox(&treasurer).await["unread"], 0);
    f.post(&format!("{path}/approve"), &chair, json!({"target":t}), 200)
        .await;
    server::sweep_notifications(&f.pool).await.unwrap();
    assert_eq!(f.inbox(&chair).await["unread"], 0);
    assert_eq!(reminders().await?, 2);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn websocket_signals_commits_and_stops_after_logout() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let author = f.sign_in(PLANNING).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("ws://{}/ws?term_id={}", listener.local_addr()?, f.term());
    let app = f.app.clone();
    let task = tokio::spawn(async move { axum::serve(listener, app).await });
    let denied = connect_async(&url).await;
    assert!(
        matches!(denied,Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status()==401)
    );
    let mut request = url.into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {chair}").parse()?);
    let (mut socket, _) = connect_async(request).await?;
    let wait = Duration::from_secs(5);
    let sync = timeout(wait, socket.next()).await?.unwrap()?;
    assert_eq!(
        serde_json::from_str::<Value>(sync.to_text()?)?,
        json!({"event":"notification.sync"})
    );
    f.submit_plan(&author).await;
    let event = timeout(wait, socket.next()).await?.unwrap()?;
    assert_eq!(
        serde_json::from_str::<Value>(event.to_text()?)?,
        json!({"event":"notification.created"})
    );
    f.request("POST", "auth/logout", &chair, json!({}), 200)
        .await;
    assert!(matches!(
        timeout(wait, socket.next()).await?,
        Some(Ok(Message::Close(_)))
    ));
    task.abort();
    f.finish().await
}

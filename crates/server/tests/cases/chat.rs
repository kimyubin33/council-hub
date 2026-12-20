use super::*;

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn earlier_pages_do_not_roll_back_read_receipts() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let chair = f.sign_in(CHAIR).await;
    let room = f.room("기획부").await?;
    let chat = format!("rooms/{room}/messages");
    for i in 0..52 {
        f.post(&chat, &lead, json!({"body":format!("준비 {i}")}), 200)
            .await;
    }
    let page = f.get(&chair, &chat, 200).await;
    assert_eq!(page["more"], true);
    let messages = &page["messages"];
    assert_eq!(messages[0]["body"], "준비 51");
    let older = f
        .get(
            &chair,
            &format!("{chat}?before_seq={}", messages[49]["seq"]),
            200,
        )
        .await;
    assert_eq!(older["messages"][0]["body"], "준비 1");
    assert_eq!(older["more"], false);
    for m in [&messages[0], &older["messages"][0]] {
        f.request(
            "PUT",
            &format!("messages/{}/read", text(&m["id"])),
            &chair,
            json!({}),
            200,
        )
        .await;
    }
    assert_eq!(
        f.get(&chair, &chat, 200).await["through"],
        messages[0]["seq"]
    );
    f.finish().await
}
use futures_util::StreamExt;
use tokio::time::{Duration, timeout};
use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn files_and_mentions_respect_current_room_and_retry_context() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let chair = f.sign_in(CHAIR).await;
    let room = f.room("기획부").await?;
    let plaza = f.room("전체 광장").await?;
    let chat = format!("rooms/{room}/messages");
    let options = format!("rooms/{room}/chat-options");
    f.get(&other, &options, 403).await;
    f.get(&other, &chat, 403).await;
    f.submit_plan(&lead).await;
    let uploaded = f
        .post(
            &format!("rooms/{room}/files"),
            &lead,
            json!({"name":"첨부.txt","data":"YWJj"}),
            200,
        )
        .await;
    let choices = f.get(&lead, &options, 200).await;
    assert!(!choices["people"].to_string().contains(f.user(PR)));
    assert!(choices["people"].to_string().contains(f.user(CHAIR)));
    let doc = &choices["documents"][0]["id"];
    assert!(doc.is_string());
    f.get(&other, &format!("records/{}", text(doc)), 200).await;
    let file = &uploaded["version_id"];
    assert_eq!(choices["files"][0]["id"], *file);
    let body = json!({"body":"계획 확인 부탁드립니다","links":{"mentions":[f.user(CHAIR)],"file_version":file,"document_version":doc}});
    f.post(&format!("rooms/{plaza}/messages"), &lead, body.clone(), 404)
        .await;
    f.post(
        &chat,
        &lead,
        json!({"body":"불가","links":{"mentions":[f.user(PR)]}}),
        400,
    )
    .await;
    let sent = f
        .change("POST", &chat, &lead, body.clone(), "attach", 200)
        .await;
    assert_eq!(
        f.change("POST", &chat, &lead, body, "attach", 200).await,
        sent
    );
    f.change(
        "POST",
        &chat,
        &lead,
        json!({"body":"계획 확인 부탁드립니다"}),
        "attach",
        409,
    )
    .await;
    let page = f.get(&chair, &chat, 200).await;
    let m = &page["messages"][0];
    assert_eq!(m["mentioned"], true);
    assert_eq!(m["file"]["id"], *file);
    assert_eq!(m["document"]["id"], *doc);
    assert_eq!(m["author"], f.account(PLANNING)["name"]);
    let unread = f.collection("conversations");
    let first = f.get(&chair, &unread, 200).await;
    assert_eq!(first["rooms"][0]["mentions"], 1);
    assert!(
        first["rooms"][0]["last_mention"]
            .as_i64()
            .is_some_and(|n| n > 0)
    );
    assert!(
        !f.get(&other, &unread, 200)
            .await
            .to_string()
            .contains(&room.to_string())
    );
    let read = format!("messages/{}/read", text(&m["id"]));
    f.request("PUT", &read, &other, json!({}), 403).await;
    f.request("PUT", &read, &chair, json!({}), 200).await;
    let later = f.get(&chair, &unread, 200).await;
    assert!(!later.to_string().contains(&room.to_string()));
    let page = f.get(&lead, &chat, 200).await;
    assert_eq!(page["messages"][0]["readers"], 1);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn thread_like_edit_delete_and_search_hide_removed_text() -> Result {
    let f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let lead = f.sign_in(PLANNING).await;
    let room = f.room("기획부").await?;
    let chat = format!("rooms/{room}/messages");
    let sent = f.post(&chat, &lead, json!({"body":"고유질문"}), 200).await;
    let id = text(&sent["id"]);
    let reply = json!({"body":"세부 답변","links":{"reply_to":id}});
    f.post(
        &format!("rooms/{}/messages", f.room("전체 광장").await?),
        &chair,
        reply.clone(),
        404,
    )
    .await;
    f.post(&chat, &chair, reply.clone(), 200).await;
    let like = format!("messages/{id}/like");
    for _ in 0..2 {
        f.request("PUT", &like, &chair, json!({"active":true}), 200)
            .await;
    }
    let thread = format!("{chat}?thread_id={id}");
    let page = f.get(&lead, &thread, 200).await;
    assert_eq!(page["messages"].as_array().unwrap().len(), 2);
    assert_eq!(page["messages"][0]["parent"], "고유질문");
    assert_eq!(page["messages"][1]["replies"], 1);
    assert_eq!(page["messages"][1]["likes"], 1);
    let path = format!("messages/{id}");
    f.change("DELETE", &path, &chair, json!({"version":1}), "remove", 403)
        .await;
    f.change(
        "PATCH",
        &path,
        &lead,
        json!({"body":"고유질문 수정","version":1}),
        "edit",
        200,
    )
    .await;
    f.change("DELETE", &path, &lead, json!({"version":1}), "stale", 409)
        .await;
    for _ in 0..2 {
        f.change("DELETE", &path, &lead, json!({"version":2}), "del", 200)
            .await;
    }
    f.post(&chat, &chair, reply, 404).await;
    let page = f.get(&lead, &thread, 200).await;
    assert_eq!(page["messages"][1]["deleted"], true);
    assert!(!page.to_string().contains("고유질문"));
    assert_eq!(
        f.get(&lead, &format!("{chat}?q=고유질문"), 200).await["messages"],
        json!([])
    );
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_versions WHERE message_id=$1")
            .bind(id.parse::<Uuid>()?)
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(total, 3);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn chat_socket_is_scoped_and_finance_is_read_only() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let chair = f.sign_in(CHAIR).await;
    let finance = format!("rooms/{}/messages", f.room("회계실").await?);
    let page = f.get(&chair, &finance, 200).await;
    let item = format!("messages/{}", text(&page["messages"][0]["id"]));
    f.request("PUT", &format!("{item}/read"), &chair, json!({}), 200)
        .await;
    f.request(
        "PUT",
        &format!("{item}/like"),
        &chair,
        json!({"active":true}),
        403,
    )
    .await;
    f.post(&finance, &chair, json!({"body":"불가"}), 403).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("ws://{}/ws?term_id={}", listener.local_addr()?, f.term());
    let app = f.app.clone();
    let task = tokio::spawn(async move { axum::serve(listener, app).await });
    let mut req = url.into_client_request()?;
    req.headers_mut()
        .insert("Authorization", format!("Bearer {lead}").parse()?);
    let (mut socket, _) = connect_async(req).await?;
    let first = timeout(Duration::from_secs(3), socket.next())
        .await?
        .unwrap()?;
    assert!(first.to_text()?.contains("notification.sync"));
    let other = format!("rooms/{}/messages", f.room("홍보부").await?);
    f.post(&other, &chair, json!({"body":"다른 부서"}), 200)
        .await;
    assert!(
        timeout(Duration::from_millis(680), socket.next())
            .await
            .is_err()
    );
    let own = format!("rooms/{}/messages", f.room("기획부").await?);
    let sent = f
        .post(&own, &chair, json!({"body":"공개 신호 시험"}), 200)
        .await;
    let now = std::time::Instant::now();
    let signal = timeout(Duration::from_secs(1), socket.next())
        .await?
        .unwrap()?;
    assert_eq!(
        serde_json::from_str::<Value>(signal.to_text()?)?,
        json!({"event":"chat.updated"})
    );
    let data = f.get(&lead, &own, 200).await;
    assert_eq!(data["messages"][0]["id"], sent["id"]);
    eprintln!("chat signal + reload: {:?}", now.elapsed());
    task.abort();
    f.finish().await
}

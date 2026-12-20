use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

fn event(start: i64) -> Value {
    json!({"details":{"title":"주간 기획 회의","start":start,"end":start+3600,"all_day":false,"repeat":"weekly","reminder":60}})
}
fn month(t: i64) -> String {
    let d = time::OffsetDateTime::from_unix_timestamp(t + 32400).unwrap();
    format!("{:04}-{:02}", d.year(), d.month() as u8)
}
async fn feed(f: &Fixture, key: &str, status: u16) -> Result<String> {
    let r = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/calendar.ics?token={key}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r.status().as_u16(), status);
    Ok(String::from_utf8(
        to_bytes(r.into_body(), 1024 * 1024).await?.to_vec(),
    )?)
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn calendar_scope_retries_and_deletion() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let chair = f.sign_in(CHAIR).await;
    let peer = f.sign_in(PLANNING + 1).await;
    let start = now() as i64 / 60 * 60 + 1800;
    let path = f.collection("events");
    let query = format!("{path}&month={}", month(start));
    let new = event(start);
    let created = f
        .change("POST", &path, &lead, new.clone(), "same", 200)
        .await;
    assert_eq!(
        created,
        f.change("POST", &path, &lead, new.clone(), "same", 200)
            .await
    );
    let edit = f.collection(&format!("events/{}", text(&created["id"])));
    let mut input = new.clone();
    input["revision"] = json!(1);
    for token in [&other, &chair] {
        assert_eq!(f.get(token, &query, 200).await["events"], json!([]));
        f.change("PATCH", &edit, token, input.clone(), "edit", 404)
            .await;
    }
    input["room_id"] = json!(f.room("기획부").await?);
    input["details"]["attendees"] = json!([f.user(PR)]);
    f.change("PATCH", &edit, &lead, input.clone(), "edit", 403)
        .await;
    input["details"]["attendees"] = json!([f.user(PLANNING + 1)]);
    f.change("PATCH", &edit, &lead, input.clone(), "edit", 200)
        .await;
    assert_eq!(f.get(&other, &query, 200).await["events"], json!([]));
    let list = f.get(&peer, &query, 200).await;
    assert_eq!(list["events"][0]["editable"], false);
    assert!(!list["events"][0]["starts"].as_array().unwrap().is_empty());
    f.change("PATCH", &edit, &chair, input.clone(), "stale", 409)
        .await;
    input["revision"] = json!(2);
    f.change("PATCH", &edit, &peer, input.clone(), "other", 403)
        .await;
    f.change("PATCH", &edit, &chair, input, "move", 200).await;
    let alerts = f.collection("event-reminders");
    let item = f.get(&peer, &alerts, 200).await["items"][0].clone();
    assert_eq!(item["id"], created["id"]);
    f.post(&alerts, &peer, item, 200).await;
    assert_eq!(f.get(&peer, &alerts, 200).await["items"], json!([]));
    f.change("DELETE", &edit, &lead, json!({"revision":3}), "remove", 200)
        .await;
    assert_eq!(f.get(&lead, &query, 200).await["events"], json!([]));
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn subscription_rotates_and_deadline_resolves() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let (doc, target) = f.submit_plan(&lead).await;
    let path = format!(
        "{}&month={}",
        f.collection("events"),
        month(now() as i64 + 259200)
    );
    let page = f.get(&lead, &path, 200).await;
    assert!(
        page["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["record_id"] == target["version"])
    );
    let mut e = event(now() as i64 / 60 * 60 + 1200);
    e["details"]["record_id"] = target["version"].clone();
    f.post(&f.collection("events"), &lead, e, 200).await;
    let url = f.collection("calendar/subscription");
    let first = f.post(&url, &lead, json!({}), 200).await;
    let token = text(&first["token"]);
    let ics = feed(&f, token, 200).await?;
    assert!(
        ics.contains("SUMMARY:주간 기획 회의")
            && ics.contains("RRULE:FREQ=WEEKLY")
            && ics.contains("TRIGGER:-PT60M")
    );
    let export = f.get(&chair, &f.collection("calendar/export"), 200).await;
    assert!(!text(&export["ics"]).contains("주간 기획 회의"));
    let second = f.post(&url, &lead, json!({}), 200).await;
    feed(&f, token, 401).await?;
    f.request("DELETE", &url, &lead, json!({}), 200).await;
    feed(&f, text(&second["token"]), 401).await?;
    for user in [&chair, &vice] {
        f.post(
            &format!("{doc}/approve"),
            user,
            json!({"target":target}),
            200,
        )
        .await;
    }
    assert!(
        f.get(&lead, &path, 200).await["deadlines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["record_id"] != target["version"])
    );
    f.finish().await
}

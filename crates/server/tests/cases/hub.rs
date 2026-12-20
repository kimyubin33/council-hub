use super::*;
#[path = "work.rs"]
mod work;

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn hub_tasks_scope_retry_and_deadlines() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let peer = f.sign_in(PLANNING + 1).await;
    let chair = f.sign_in(CHAIR).await;
    let path = f.collection("tasks");
    let task = json!({"title":"준비물 확인","due":"2026-12-20","owner_id":f.user(PLANNING),"backup_id":f.user(PLANNING+1),"weight":3});
    f.post(&path, &other, task.clone(), 403).await;
    let created = f
        .change("POST", &path, &lead, task.clone(), "one", 200)
        .await;
    assert_eq!(
        created,
        f.change("POST", &path, &lead, task, "one", 200).await
    );
    let id = text(&created["id"]);
    let patch = f.collection(&format!("tasks/{id}"));
    assert_eq!(f.get(&other, &path, 200).await["tasks"], json!([]));
    assert_eq!(f.get(&peer, &path, 200).await["tasks"][0]["mine"], false);
    let home = f.get(&lead, &f.collection("hub"), 200).await;
    assert_eq!(home["tasks"][0]["id"], id);
    assert!(home["bank"].is_null());
    assert!(f.get(&chair, &f.collection("hub"), 200).await["bank"].is_object());
    let done = json!({"done":true,"revision":1});
    f.change("PATCH", &patch, &peer, done.clone(), "done", 404)
        .await;
    for _ in 0..2 {
        f.change("PATCH", &patch, &lead, done.clone(), "done", 200)
            .await;
    }
    f.change("PATCH", &patch, &lead, done, "again", 409).await;
    let t = &f.get(&lead, &path, 200).await["tasks"][0];
    assert_eq!(t["done"], true);
    assert_eq!(t["past"], false);
    assert!(f.get(&lead, &f.collection("hub"), 200).await["tasks"].is_null());
    sqlx::query("UPDATE task_progress SET completed_at=now()-interval '25 hours' WHERE id=$1")
        .bind(id.parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    assert_eq!(f.get(&lead, &path, 200).await["tasks"][0]["past"], true);
    f.change(
        "PATCH",
        &patch,
        &lead,
        json!({"done":false,"revision":2}),
        "undo",
        200,
    )
    .await;
    let month = format!("{}&month=2026-12", f.collection("events"));
    assert!(
        f.get(&lead, &month, 200)
            .await
            .to_string()
            .contains("준비물 확인")
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn hub_search_separates_publications_from_private_rooms() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let start = now() / 60 * 60 + 900;
    f.post(&f.collection("events"),&lead,json!({"details":{"title":"PlanTest","start":start,"end":start+1800,"repeat":"none","all_day":false}}),200).await;
    f.submit_plan(&lead).await;
    let records = f
        .get(&other, &format!("{}&q=12", f.collection("find")), 200)
        .await;
    let doc = records["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == "학과 행사 계획안")
        .unwrap();
    let yesterday = time::OffsetDateTime::now_utc().date() - time::Duration::days(1);
    f.post(
        &f.collection("tasks"),
        &lead,
        json!({"title":"서류 확인","due":yesterday.to_string(),"record_id":doc["id"],
        "owner_id":f.user(PLANNING),"backup_id":f.user(PLANNING+1),"weight":2}),
        200,
    )
    .await;
    let row = &f.get(&lead, &f.collection("tasks"), 200).await["tasks"][0];
    assert_eq!(row["source"], doc["title"]);
    let key = f.get(&lead, &f.collection("hub"), 200).await["notices"][0]["key"].clone();
    let read = f.collection("hub/read");
    f.request("PUT", &read, &other, json!({"key":key}), 404)
        .await;
    f.request("PUT", &read, &lead, json!({"key":key}), 200)
        .await;
    assert_eq!(
        f.get(&lead, &f.collection("hub"), 200).await["notices"][0]["read"],
        true
    );
    let path = f.collection("find");
    for (q, kind) in [("PlanTest", "event"), ("%23%EA%B8%B0%ED%9A%8D", "record")] {
        let uri = format!("{path}&q={q}");
        let own = f.get(&lead, &uri, 200).await;
        assert!(
            own["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["kind"] == kind)
        );
        let r = f.get(&other, &uri, 200).await;
        if kind == "event" {
            assert_eq!(r["items"], json!([]));
        } else {
            assert!(!r["items"].as_array().unwrap().is_empty());
            assert!(
                r["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|i| i["kind"] == kind && i.get("room_id").is_none())
            );
        }
    }
    assert_eq!(
        f.get(&lead, &f.collection("hub"), 200).await["events"][0]["title"],
        "PlanTest"
    );
    f.get(&lead, &f.collection("audit-log/changes"), 403).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn hub_notification_preferences_and_account_changes() -> Result {
    let f = Fixture::council().await?;
    let lead = f.sign_in(PLANNING).await;
    let old = f.sign_in(PLANNING).await;
    let path = f.collection("preferences");
    let mut p = json!({"app":["mention"],"mobile":["result"],"quiet":[1380,480],"mascot":false,"local_ai":true});
    f.request("PUT", &path, &lead, p.clone(), 200).await;
    assert_eq!(f.get(&old, &path, 200).await["prefs"], p);
    p["reduced"] = json!(true);
    f.request("PUT", &path, &lead, p.clone(), 200).await;
    assert_eq!(f.get(&old, &f.collection("hub"), 200).await["prefs"], p);
    for (field, value) in [("app", "requested"), ("mobile", "delegation")] {
        p[field] = json!([value]);
        f.request("PUT", &path, &lead, p.clone(), 400).await;
        p[field] = json!([]);
    }
    let password = f.account(PLANNING)["password"].clone();
    let next = Uuid::now_v7().to_string();
    f.post(
        "auth/security",
        &lead,
        json!({"operation":"password","password":password,"new_password":next}),
        200,
    )
    .await;
    f.get(&old, "sessions", 401).await;
    let r = f
        .post(
            "auth/security",
            &lead,
            json!({"operation":"enroll","password":next}),
            200,
        )
        .await;
    let code = TOTP::from_url(text(&r["uri"])).unwrap().generate(now());
    f.post(
        "auth/security",
        &lead,
        json!({"operation":"confirm","code":code}),
        200,
    )
    .await;
    assert_eq!(f.get(&lead, &path, 200).await["totp"], true);
    assert_eq!(
        f.login(f.account(PLANNING), "보안 시험", &next, 200).await["totp_required"],
        true
    );
    f.finish().await
}

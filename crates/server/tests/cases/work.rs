use super::*;

fn day(diff: i64) -> String {
    (time::OffsetDateTime::now_utc() + time::Duration::hours(9) + time::Duration::days(diff))
        .date()
        .to_string()
}
fn assignment(f: &Fixture, diff: i64) -> Value {
    json!({"owner_id":f.user(PLANNING),"backup_id":f.user(PLANNING+1),"due":day(diff),"weight":3,"title":"축제 현수막"})
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn work_load_pairs_corrections_and_exam_windows() -> Result {
    let f = Fixture::council().await?;
    let owner = f.sign_in(PLANNING).await;
    let chair = f.sign_in(CHAIR).await;
    let other = f.sign_in(PR).await;
    let tasks = f.collection("tasks");
    let hub = f.collection("hub");
    for invalid in [
        json!({"backup_id":null}),
        json!({"backup_id":f.user(PLANNING)}),
        json!({"weight":4}),
    ] {
        let mut v = assignment(&f, 1);
        v.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        f.post(&tasks, &owner, v, 400).await;
    }
    let v = f.post(&tasks, &owner, assignment(&f, 1), 200).await;
    let path = f.collection(&format!("tasks/{}", text(&v["id"])));
    let view = f.get(&other, &hub, 200).await;
    let load = &view["workload"];
    let members = load["members"].as_array().unwrap();
    assert_eq!(members.len(), 10);
    for (id, units) in [(PLANNING, 6), (PLANNING + 1, 3), (PR, 0)] {
        let p = members.iter().find(|m| m["id"] == f.user(id)).unwrap();
        assert_eq!(
            p["primary_units"].as_i64().unwrap() + p["secondary_units"].as_i64().unwrap(),
            units
        );
    }
    assert!(!load.to_string().contains("현수막"));
    // Total weight 30, mean 3. Equality at either boundary is not an alert.
    for (i, weight) in [3, 5, 5, 2, 2].into_iter().enumerate() {
        let pair = if i == 0 { PLANNING } else { PR + 1 };
        let mut next = assignment(&f, 2);
        next["owner_id"] = json!(f.user(PR));
        next["backup_id"] = json!(f.user(pair));
        next["weight"] = json!(weight);
        f.post(&tasks, &chair, next, 200).await;
    }
    let limits = f.get(&owner, &hub, 200).await;
    let load = &limits["workload"];
    assert_eq!(load["total"], 60);
    for (who, flag) in [
        (PLANNING, false),
        (PLANNING + 1, false),
        (CHAIR, true),
        (PR, true),
    ] {
        let p = load["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == f.user(who))
            .unwrap();
        assert_eq!(p["unbalanced"], flag);
    }
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"op":"weight","weight":5,"revision":1}),
        "early",
        409,
    )
    .await;
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"done":true,"revision":1}),
        "done",
        200,
    )
    .await;
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"op":"weight","weight":5,"revision":2}),
        "change",
        200,
    )
    .await;
    let row = &f.get(&owner, &tasks, 200).await["tasks"][0];
    assert_eq!(row["weight"], 5);
    assert_eq!(row["done"], true);
    let e = json!({"revision":0,"periods":[day(0)]});
    f.change("PUT", &tasks, &owner, e.clone(), "bad", 403).await;
    f.change(
        "PUT",
        &tasks,
        &chair,
        json!({"revision":0,"periods":[day(0),day(2)]}),
        "overlap",
        400,
    )
    .await;
    f.change("PUT", &tasks, &chair, e.clone(), "exam", 200)
        .await;
    f.change("PUT", &tasks, &chair, e, "conflict", 409).await;
    let exam = &f.get(&owner, &hub, 200).await["workload"];
    assert_eq!(exam["paused"], true);
    assert!(
        exam["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["unbalanced"] == false
                && m["primary_units"] == 0
                && m["secondary_units"] == 0)
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn work_handoff_requires_backup_and_explicit_decision() -> Result {
    let f = Fixture::council().await?;
    let owner = f.sign_in(PLANNING).await;
    let backup = f.sign_in(PLANNING + 1).await;
    let other = f.sign_in(PR).await;
    let tasks = f.collection("tasks");
    let v = f.post(&tasks, &owner, assignment(&f, 2), 200).await;
    let path = f.collection(&format!("tasks/{}", text(&v["id"])));
    let req = json!({"op":"request","revision":1,"reason":"현장 수업과 겹침"});
    f.change("PATCH", &path, &backup, req.clone(), "bad", 404)
        .await;
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"op":"request","revision":1,"reason":"두\n줄"}),
        "lines",
        400,
    )
    .await;
    for _ in 0..2 {
        f.change("PATCH", &path, &owner, req.clone(), "repeat", 200)
            .await;
    }
    let b = &f.get(&backup, &tasks, 200).await["tasks"][0];
    assert_eq!(b["mine"], false);
    assert_eq!(b["reason"], req["reason"]);
    assert!(
        f.get(&backup, &f.collection("hub"), 200).await["notices"]
            .to_string()
            .contains("넘김")
    );
    assert!(
        !f.get(&other, &tasks, 200)
            .await
            .to_string()
            .contains("현장")
    );
    let yes = json!({"op":"accept","revision":2});
    f.change("PATCH", &path, &owner, yes.clone(), "self", 404)
        .await;
    f.change("PATCH", &path, &other, yes.clone(), "outsider", 404)
        .await;
    f.change("PATCH", &path, &backup, yes, "yes", 200).await;
    f.change(
        "PATCH",
        &path,
        &backup,
        json!({"op":"decline","revision":2}),
        "no",
        409,
    )
    .await;
    let b = &f.get(&backup, &tasks, 200).await["tasks"][0];
    assert_eq!(b["mine"], true);
    assert!(b["reason"].is_null());
    assert_eq!(b["revision"], 3);
    f.change(
        "PATCH",
        &path,
        &backup,
        json!({"revision":3,"op":"request","reason":"현장 출장"}),
        "back",
        200,
    )
    .await;
    f.change(
        "PATCH",
        &path,
        &backup,
        json!({"revision":4,"done":true}),
        "busy",
        409,
    )
    .await;
    f.change(
        "PATCH",
        &path,
        &backup,
        json!({"revision":4,"op":"cancel"}),
        "cancel",
        200,
    )
    .await;
    assert!(f.get(&backup, &tasks, 200).await["tasks"][0]["reason"].is_null());
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"done":true,"revision":3}),
        "old",
        404,
    )
    .await;
    f.finish().await
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn work_declined_request_returns_for_scoped_reassignment() -> Result {
    let f = Fixture::council().await?;
    let owner = f.sign_in(PLANNING).await;
    let backup = f.sign_in(PLANNING + 1).await;
    let other = f.sign_in(PR).await;
    let chair = f.sign_in(CHAIR).await;
    let tasks = f.collection("tasks");
    let v = f.post(&tasks, &owner, assignment(&f, 2), 200).await;
    let path = f.collection(&format!("tasks/{}", text(&v["id"])));
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"op":"request","revision":1,"reason":"출장"}),
        "ask",
        200,
    )
    .await;
    f.change(
        "PATCH",
        &path,
        &backup,
        json!({"op":"decline","revision":2}),
        "decline",
        200,
    )
    .await;
    let change = json!({"op":"reassign","revision":3,"owner_id":f.user(PR),"backup_id":f.user(PR+1),"due":day(3)});
    f.change("PATCH", &path, &other, change.clone(), "forbidden", 404)
        .await;
    f.change("PATCH", &path, &owner, change.clone(), "scope", 403)
        .await;
    assert_eq!(
        f.get(&chair, &tasks, 200).await["tasks"][0]["handoff"],
        "declined"
    );
    f.change("PATCH", &path, &chair, change, "move", 200).await;
    assert!(
        f.get(&owner, &tasks, 200).await["tasks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(f.get(&other, &tasks, 200).await["tasks"][0]["mine"], true);
    f.finish().await
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn work_deadline_thresholds_and_repeat_explanations() -> Result {
    let f = Fixture::council().await?;
    let owner = f.sign_in(PLANNING).await;
    let backup = f.sign_in(PLANNING + 1).await;
    let chair = f.sign_in(CHAIR).await;
    let tasks = f.collection("tasks");
    for days in [0, -1, -4, -8, -5] {
        f.post(&tasks, &owner, assignment(&f, days), 200).await;
    }
    let list = f.get(&backup, &tasks, 200).await;
    let rows = list["tasks"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|v| v["stage"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [3, 2, 3, 1, 0]
    );
    assert!(rows.iter().all(|r| r["mine"] == false));
    assert_eq!(
        f.get(&chair, &tasks, 200).await["tasks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(
        f.get(&chair, &f.collection("hub"), 200).await["notices"]
            .to_string()
            .contains("재배정")
    );
    let path = f.collection(&format!("tasks/{}", text(&rows[0]["id"])));
    f.change(
        "PATCH",
        &path,
        &owner,
        json!({"op":"request","revision":1,"reason":"늦음"}),
        "late",
        409,
    )
    .await;
    let move_without_minutes = json!({"op":"reassign","revision":1,"owner_id":f.user(PR),"backup_id":f.user(PR+1),"due":day(3)});
    f.change(
        "PATCH",
        &path,
        &chair,
        move_without_minutes,
        "no-record",
        400,
    )
    .await;
    // Three third-stage occurrences today. Require discussion, never move
    // an assignment or modify membership just because a threshold was met.
    for _ in 0..2 {
        f.post(&tasks, &owner, assignment(&f, -4), 200).await;
    }
    let all = f.get(&owner, &tasks, 200).await;
    let cases = all["tasks"].as_array().unwrap();
    assert!(cases.iter().any(|r| r["stage"] == 4));
    assert!(cases.iter().all(|r| r["mine"] == true));
    let record:Uuid=sqlx::query_scalar("INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at,created_by)
        SELECT org_id,term_id,id,'minutes','Confirmed','분담 점검 회의록','현수막 담당을 홍보부로 변경',clock_timestamp(),$1
        FROM rooms WHERE id=$2 RETURNING id")
        .bind(f.user(CHAIR).parse::<Uuid>()?).bind(f.room("전체 광장").await?).fetch_one(&f.pool).await?;
    let moved = json!({"op":"reassign","revision":1,"owner_id":f.user(PR),"backup_id":f.user(PR+1),"due":day(3),"minutes_id":record});
    f.change("PATCH", &path, &chair, moved, "record", 200).await;
    let after = f.get(&owner, &tasks, 200).await;
    assert!(
        after["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["stage"] == 4)
    );
    f.finish().await
}

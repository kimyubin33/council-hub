use super::*;

#[path = "closing.rs"]
mod closing;

async fn fixture() -> Result<Case> {
    let c = Case::new().await?;
    sqlx::query("UPDATE terms SET starts_on='2019-01-01' WHERE id=$1")
        .bind(c.f.term().parse::<Uuid>()?)
        .execute(&c.f.pool)
        .await?;
    Ok(c)
}
fn statement(date: &str, balance: &str) -> Value {
    json!({"statement":{"bank":"가상 은행","columns":{"fields":[0,1,2,3,4],"skip":1},
        "rows":[{"date":date,"delta":"-55000","balance":balance,"memo":"비공개 계좌 정보"}]}})
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn publish_totals_only_replay_once_reserve_entries_and_recheck_before_close() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let entry = posted(&c, &cash).await;
    let list = f.collection("bank-statements");
    let file = statement("2020-02-26", "-55000");
    f.post(&list, &c.other, file.clone(), 403).await;
    let (a, b) = tokio::join!(
        f.change("POST", &list, &cash, file.clone(), "bank-import", 200),
        f.change("POST", &list, &cash, file.clone(), "bank-import", 200)
    );
    assert_eq!(a, b);
    f.post(&list, &cash, file, 409).await;
    let id = text(&a["id"]);
    let url = format!("reconciliations/{id}");
    let update = format!("{url}/match");
    let panel = f.get(&cash, &url, 200).await;
    assert_eq!(panel["links"][0]["entry"], entry["entry_id"]);
    assert_eq!(panel["links"][0]["kind"], "auto");
    assert_eq!(panel["rows"][0]["memo"], "비공개 계좌 정보");
    f.get(&c.other, &url, 403).await;
    let public = f.get(&c.other, &list, 200).await;
    assert_eq!(public["months"][0]["difference"], "0");
    assert_eq!(public["months"][0]["unpaired"], 0);
    assert_eq!(public["months"][0]["paired"], 1);
    assert!(!public.to_string().contains("비공개") && !public.to_string().contains("가상 은행"));
    let undo = json!({"revision":1,"action":{"op":"undo","row":0}});
    f.post(&update, &c.lead, undo.clone(), 403).await;
    f.post(&update, &cash, undo.clone(), 200).await;
    f.post(&update, &cash, undo, 409).await;
    f.post(
        &update,
        &cash,
        json!({"revision":2,"action":{"op":"pair","row":0,"entry":entry["entry_id"]}}),
        200,
    )
    .await;
    assert_eq!(f.get(&cash, &url, 200).await["links"][0]["kind"], "manual");
    f.post(
        &f.collection("ledger/reversals"),
        &cash,
        json!({"entry_id":entry["entry_id"],"date":"2020-02-29","reason":"환불"}),
        200,
    )
    .await;
    let live = f.get(&cash, &list, 200).await;
    assert_eq!(live["months"][0]["difference"], "-55000");
    assert_eq!(live["months"][0]["unpaired"], 1);
    let closing=sqlx::query("INSERT INTO period_closings(org_id,month_start,created_by) SELECT org_id,month_start,created_by FROM bank_current").execute(&f.pool).await;
    assert_eq!(
        closing
            .unwrap_err()
            .as_database_error()
            .and_then(|e| e.constraint()),
        Some("bank_reconciliation")
    );
    let mut fixed = statement("2020-02-26", "-55000");
    fixed["statement"]["rows"]
        .as_array_mut()
        .unwrap()
        .push(json!({"date":"2020-02-29","delta":"55000","balance":"0","memo":"환불"}));
    fixed["replace"] = a["id"].clone();
    fixed["revision"] = json!(3);
    let result = f.post(&list, &cash, fixed, 200).await;
    f.get(&cash, &url, 409).await;
    sqlx::query("INSERT INTO period_closings(org_id,month_start,created_by) SELECT org_id,month_start,created_by FROM bank_current").execute(&f.pool).await?;
    f.post(
        &format!("reconciliations/{}/match", text(&result["id"])),
        &cash,
        json!({"revision":1,"action":{"op":"undo","row":0}}),
        409,
    )
    .await;
    c.f.finish().await
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn monthly_rotation_notes_replacement_and_invalid_uploads() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let list = f.collection("bank-statements");
    for invalid in [
        statement("2020-02-30", "0"),
        statement("2018-01-01", "0"),
        statement("2020-01-01", "1.2"),
    ] {
        f.post(&list, &cash, invalid, 400).await;
    }
    let mut broken = statement("2020-02-01", "0");
    broken["statement"]["columns"]["fields"] = json!([0, 1, 2, 3, 3]);
    f.post(&list, &cash, broken, 400).await;
    let first = f
        .post(&list, &cash, statement("2020-01-01", "200"), 200)
        .await;
    let url = format!("reconciliations/{}", text(&first["id"]));
    let update = format!("{url}/match");
    for reason in ["  ", "미기장 이자"] {
        f.post(
            &update,
            &cash,
            json!({"revision":1,"action":{"op":"missing","row":0,"reason":reason}}),
            if reason.trim().is_empty() { 400 } else { 200 },
        )
        .await;
    }
    assert_eq!(
        f.get(&peer, &url, 200).await["links"][0]["reason"],
        "미기장 이자"
    );
    let overview = f.get(&c.chair, &list, 200).await;
    assert_eq!(overview["months"][0]["noted"], 1);
    assert_eq!(overview["months"][0]["difference"], "200");
    assert!(!overview.to_string().contains("미기장 이자"));
    f.post(&list, &cash, statement("2020-03-01", "0"), 200)
        .await;
    f.post(&list, &cash, statement("2020-02-01", "0"), 409)
        .await;
    f.post(&list, &peer, statement("2020-02-01", "0"), 200)
        .await;
    assert_eq!(
        f.get(&peer, &list, 200).await["presets"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp() WHERE id=$1")
        .bind(f.term().parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    assert_eq!(f.get(&cash, &url, 200).await["edit"], false);
    f.post(
        &update,
        &cash,
        json!({"revision":2,"action":{"op":"undo","row":0}}),
        403,
    )
    .await;
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn adjacent_month_cannot_reuse_a_posting_or_break_a_sealed_match() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let entry = posted(&c, &cash).await;
    let list = f.collection("bank-statements");
    let mar = f
        .post(&list, &cash, statement("2020-03-03", "-55000"), 200)
        .await;
    let url = format!("reconciliations/{}", text(&mar["id"]));
    assert_eq!(
        f.get(&cash, &url, 200).await["links"][0]["entry"],
        entry["entry_id"]
    );
    let feb = f
        .post(&list, &peer, statement("2020-02-29", "-55000"), 200)
        .await;
    let feb_url = format!("reconciliations/{}", text(&feb["id"]));
    let view = f.get(&cash, &feb_url, 200).await;
    assert_eq!(view["postings"], json!([]));
    assert_eq!(view["links"], json!([null]));
    f.post(
        &format!("{feb_url}/match"),
        &peer,
        json!({"revision":1,"action":{"op":"pair","entry":entry["entry_id"],"row":0}}),
        400,
    )
    .await;
    f.post(
        &format!("{feb_url}/match"),
        &peer,
        json!({"revision":1,"action":{"op":"missing","row":0,"reason":"이월 내역 확인"}}),
        200,
    )
    .await;
    sqlx::query("INSERT INTO period_closings(org_id,month_start,created_by) SELECT org_id,month_start,created_by FROM bank_current WHERE month_start='2020-02-01'").execute(&f.pool).await?;
    f.post(
        &format!("{url}/match"),
        &cash,
        json!({"revision":1,"action":{"op":"undo","row":0}}),
        409,
    )
    .await;
    let mut updated = statement("2020-03-10", "-55000");
    updated["replace"] = mar["id"].clone();
    updated["revision"] = json!(1);
    f.post(&list, &cash, updated, 409).await;
    assert_eq!(
        f.get(&cash, &url, 200).await["links"][0]["entry"],
        entry["entry_id"]
    );
    c.f.finish().await
}

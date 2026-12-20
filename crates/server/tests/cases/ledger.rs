use super::*;

#[path = "bank.rs"]
mod bank;
#[path = "idempotency.rs"]
mod idempotency;
#[path = "opening.rs"]
mod opening;

async fn posted(c: &Case, cash: &str) -> Value {
    let x = c.approved().await;
    settle_and_post(c, cash, &x).await
}

async fn settle_and_post(c: &Case, cash: &str, x: &str) -> Value {
    prepare_settlement(c, cash, x).await;
    let url = format!("{x}/finalize");
    c.f.post(&url, cash, json!({}), 409).await;
    c.open_ledger(cash).await;
    c.f.post(&url, cash, json!({}), 200).await
}

async fn prepare_settlement(c: &Case, cash: &str, x: &str) {
    let f = &c.f;
    let receipt = f
        .post(&format!("{x}/receipts"), &c.lead, upload("55000"), 200)
        .await;
    f.post(
        &path(&receipt, "submit-original"),
        &c.lead,
        json!({"number":receipt["number"]}),
        200,
    )
    .await;
    let b = f
        .post(
            &f.collection("binders"),
            cash,
            json!({"semester":1,"volume":1,"location":"학생회실"}),
            200,
        )
        .await;
    f.post(
        &path(&receipt, "confirm-original"),
        cash,
        json!({"binder_id":b["id"]}),
        200,
    )
    .await;
    f.post(
        &format!("{x}/settlement"),
        &c.lead,
        json!({"actual":"55000","reason":"단체 할인"}),
        200,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn official_ledger_across_departments_and_atomic_linked_reversal() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let list = f.collection("ledger");
    let verify = f.collection("ledger/verify");
    let reverse = f.collection("ledger/reversals");
    assert_eq!(f.get(&c.other, &verify, 200).await["count"], "0");
    let entry = posted(&c, &cash).await;
    let url = format!("ledger/{}", text(&entry["entry_id"]));
    let data = f.get(&c.other, &list, 200).await;
    let row = &data["rows"][0];
    assert_eq!(row["id"], entry["entry_id"]);
    assert_eq!(row["expense"], "55000");
    assert_eq!(row["balance"], "-55000");
    let figures = f.collection("ai/figures");
    let amounts = f
        .post(
            &figures,
            &c.other,
            json!({"kind":"ledger","id":row["id"]}),
            200,
        )
        .await;
    assert_eq!(
        amounts["figures"][1],
        json!({"field":"지출액","won":"55,000원"})
    );
    assert_eq!(
        amounts["figures"][2],
        json!({"field":"전표 잔액","won":"-55,000원"})
    );
    assert!(amounts.get("description").is_none());
    assert_eq!(row["line"], "준비물");
    assert_eq!(row["department_id"], f.department(1));
    let records = format!(
        "{}&kind=ledger&department_id={}&q=1",
        f.collection("records"),
        f.department(1)
    );
    let found = f.get(&c.other, &records, 200).await;
    let public = &found["records"][0];
    assert_eq!(public["id"], entry["entry_id"]);
    assert_eq!(public["actions"], json!(["read"]));
    assert!(public.get("room_id").is_none());
    let record = format!("records/{}", text(&entry["entry_id"]));
    let summary = f.get(&c.other, &record, 200).await;
    assert!(text(&summary["body"]).contains("지출 55000원"));
    assert!(summary.get("room_id").is_none());
    assert!(f.get(&cash, &record, 200).await["room_id"].is_string());
    let detail = f.get(&c.other, &url, 200).await;
    assert_eq!(detail["lines"].as_array().unwrap().len(), 2);
    assert_eq!(detail["documents"][0]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(detail["receipts"][0]["number"], row["numbers"][0]);
    assert!(detail["receipts"][0]["id"].is_null());
    assert_eq!(detail["can_reverse"], false);
    let authorized = f.get(&cash, &url, 200).await;
    assert!(authorized["receipts"][0]["id"].is_string());
    assert!(
        !summary
            .to_string()
            .contains(text(&authorized["receipts"][0]["id"]))
    );
    assert_eq!(authorized["can_reverse"], true);
    assert_eq!(text(&authorized["hash"]).len(), 64);
    let reason = "거래처에서 주문 금액 전액을 환불했습니다.";
    let change = json!({"entry_id":entry["entry_id"],"date":data["today"],"reason":reason});
    f.post(&reverse, &c.lead, change.clone(), 403).await;
    f.post(&reverse, &c.chair, change.clone(), 403).await;
    for (key, value) in [
        ("reason", "   "),
        ("date", "2020-02-28"),
        ("date", "9999-01-01"),
    ] {
        let mut invalid = change.clone();
        invalid[key] = json!(value);
        f.post(&reverse, &cash, invalid, 400).await;
    }
    sqlx::query("INSERT INTO period_closings(org_id,month_start,created_by) SELECT org_id,'2020-02-01',created_by FROM journal_entries")
        .execute(&f.pool).await?;
    let mut closed = change.clone();
    closed["date"] = json!("2020-02-29");
    f.post(&reverse, &cash, closed, 409).await;
    let (a, b) = tokio::join!(
        f.change("POST", &reverse, &cash, change.clone(), "reverse-one", 200),
        f.change("POST", &reverse, &cash, change.clone(), "reverse-one", 200)
    );
    assert_eq!(a, b);
    f.post(&reverse, &cash, change.clone(), 409).await;
    let mut twice = change;
    twice["entry_id"] = a["id"].clone();
    f.post(&reverse, &cash, twice, 409).await;
    let list = f.get(&c.other, &list, 200).await;
    assert_eq!(list["rows"][0]["original_id"], entry["entry_id"]);
    assert_eq!(list["rows"][0]["description"], reason);
    assert_eq!(list["rows"][0]["expense"], "-55000");
    assert_eq!(list["rows"][0]["balance"], "0");
    let reversed = f
        .post(
            &figures,
            &c.other,
            json!({"kind":"ledger","id":a["id"]}),
            200,
        )
        .await;
    assert_eq!(reversed["figures"][1]["won"], "-55,000원");
    assert_eq!(reversed["figures"][2]["won"], "0원");
    assert_eq!(list["rows"][1]["reverse_id"], a["id"]);
    assert_eq!(list["rows"][1]["balance"], "-55000");
    assert!(text(&f.get(&c.other, &record, 200).await["body"]).contains("정정 전표 2번"));
    let offset = format!("records/{}", text(&a["id"]));
    assert!(text(&f.get(&c.other, &offset, 200).await["body"]).contains("원전표 1번"));
    assert_eq!(f.get(&cash, &url, 200).await["can_reverse"], false);
    let proof = f.get(&c.other, &verify, 200).await;
    assert_eq!(proof["ok"], true);
    assert_eq!(proof["count"], "2");
    assert_eq!(proof["seals"], 1);
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "100000"
    );
    // Each test owns an isolated schema. Simulate an owner changing history.
    sqlx::raw_sql(
        "ALTER TABLE journal_entries DISABLE TRIGGER journal_entries_immutable;
        UPDATE journal_entries SET description='테스트 변조' WHERE seq=2;
        ALTER TABLE journal_entries ENABLE TRIGGER journal_entries_immutable;",
    )
    .execute(&f.pool)
    .await?;
    let broken = f.get(&c.other, &verify, 200).await;
    assert_eq!(broken["ok"], false);
    assert_eq!(broken["first"], "2");
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn delegate_may_not_reverse_and_archives_are_read_only() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let entry = posted(&c, &cash).await;
    let url = format!("ledger/{}", text(&entry["entry_id"]));
    let list = f.collection("ledger");
    let reverse = f.collection("ledger/reversals");
    let today = f.get(&peer, &list, 200).await["today"].clone();
    let body = json!({"entry_id":entry["entry_id"],"date":today,"reason":"주문 취소"});
    f.post(
        &f.collection("delegations"),
        &c.chair,
        json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600}),
        200,
    )
    .await;
    assert_eq!(f.get(&cash, &url, 200).await["can_reverse"], false);
    f.post(&reverse, &cash, body.clone(), 403).await;
    assert_eq!(f.get(&peer, &url, 200).await["can_reverse"], true);
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp() WHERE id=$1")
        .bind(f.term().parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    assert_eq!(f.get(&peer, &url, 200).await["can_reverse"], false);
    f.post(&reverse, &peer, body, 403).await;
    assert_eq!(
        f.get(&c.other, &f.collection("ledger/verify"), 200).await["ok"],
        true
    );
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn prior_delegated_signature_still_blocks_reversal_after_return() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let signer = f.sign_in(TREASURER).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let doc = f.post(&c.path, &c.lead, c.request(), 200).await;
    let delegation = f
        .post(
            &f.collection("delegations"),
            &c.chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600}),
            200,
        )
        .await;
    f.post(
        &approve(&doc),
        &signer,
        json!({"target":doc["target"],"delegation_id":delegation["id"]}),
        200,
    )
    .await;
    f.post(&approve(&doc), &c.vice, vote(&doc), 200).await;
    f.post(
        &format!("delegations/{}/end", text(&delegation["id"])),
        &c.chair,
        json!({}),
        200,
    )
    .await;
    let x = format!("expenses/{}", text(&doc["expense_id"]));
    let entry = settle_and_post(&c, &peer, &x).await;
    let url = format!("ledger/{}", text(&entry["entry_id"]));
    let reverse = f.collection("ledger/reversals");
    let today = f.get(&peer, &f.collection("ledger"), 200).await["today"].clone();
    let body = json!({"entry_id":entry["entry_id"],"date":today,"reason":"주문 취소"});
    let view = f.get(&signer, &url, 200).await;
    assert_eq!(view["documents"][0]["steps"][0]["delegated"], true);
    assert_eq!(view["can_reverse"], false);
    f.post(&reverse, &signer, body.clone(), 403).await;
    assert_eq!(f.get(&peer, &url, 200).await["can_reverse"], true);
    f.post(&reverse, &peer, body, 200).await;
    c.f.finish().await
}

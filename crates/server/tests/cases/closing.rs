use super::*;
use std::io::{Cursor, Read};

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn joint_seal_archives_and_freezes_month_while_reports_are_official() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let entry = posted(&c, &cash).await;
    sqlx::query("UPDATE terms SET starts_on='2020-02-29' WHERE id=$1")
        .bind(f.term().parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    let url = f.collection("closings");
    let month = format!("{url}&month=2020-02");
    let body = json!({"month":"2020-02"});
    f.post(&url, &c.other, body.clone(), 403).await;
    f.post(&url, &cash, body.clone(), 409).await;
    let report = f.collection("reports/settlement");
    f.get(
        &cash,
        &format!("{report}&from=2020-02-28&to=2020-02-01"),
        400,
    )
    .await;
    let data = f
        .get(
            &c.other,
            &format!("{report}&from=2020-02-01&to=2020-02-29"),
            200,
        )
        .await;
    assert_eq!(data["expense"], "55000");
    assert_eq!(data["lines"][0]["spent"], "55000");
    assert_eq!(data["receipts"][0]["lost"], false);
    assert!(text(&data["receipts"][0]["binder"]).contains("학생회실"));
    f.post(
        &f.collection("bank-statements"),
        &cash,
        statement("2020-02-29", "-55000"),
        200,
    )
    .await;
    let doc = f
        .change("POST", &url, &cash, body.clone(), "closing-post", 200)
        .await;
    assert_eq!(
        doc,
        f.change("POST", &url, &cash, body.clone(), "closing-post", 200)
            .await
    );
    f.post(&url, &cash, body.clone(), 409).await;
    f.post(&approve(&doc), &c.chair, vote(&doc), 200).await;
    let pending = f.get(&cash, &month, 200).await;
    assert_eq!(pending["start"], "2020-02-01");
    assert_eq!(pending["pending"], doc["id"]);
    assert_eq!(pending["closed"], false);
    f.post(&approve(&doc), &c.vice, vote(&doc), 200).await;
    let sealed = f.get(&c.other, &month, 200).await;
    assert_eq!(sealed["closed"], true);
    assert_eq!(sealed["can_download"], false);
    assert_eq!(sealed["history"][0]["hash"], pending["checks"]["head"]);
    f.get(
        &c.other,
        &format!("closings/{}/archive", text(&doc["id"])),
        403,
    )
    .await;
    f.post(&url, &cash, body, 409).await;
    f.post(
        &f.collection("ledger/reversals"),
        &cash,
        json!({"entry_id":entry["entry_id"],"date":"2020-02-29","reason":"환불"}),
        409,
    )
    .await;
    let notices: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE kind='archive'")
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(notices, 4);
    let data: Vec<u8> = sqlx::query_scalar("SELECT payload FROM closing_archives")
        .fetch_one(&f.pool)
        .await?;
    let mut z = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut manifest = String::new();
    z.by_name("SHA256SUMS.txt")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert_eq!(manifest.lines().count() + 1, z.len());
    assert!(manifest.contains("receipts/") && manifest.contains("settlement.xlsx"));
    for line in manifest.lines() {
        let (hash, name) = line.split_once("  ").unwrap();
        let mut bytes = vec![];
        z.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(
            hash,
            data_encoding::HEXLOWER
                .encode(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref())
        );
    }
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn require_advance_reason_and_reject_changed_bank_revision() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let entry = posted(&c, &cash).await;
    let bank = f
        .post(
            &f.collection("bank-statements"),
            &cash,
            statement("2020-02-29", "-55000"),
            200,
        )
        .await;
    let mut req = c.request();
    req["payment"] = json!("advance");
    req["planned_on"] = json!("2020-02-01");
    req["items"][0]["quantity"] = json!(20);
    req["total"] = json!("20000");
    let extra = f.post(&c.path, &c.lead, req, 200).await;
    for token in [&c.chair, &c.vice] {
        f.post(&approve(&extra), token, vote(&extra), 200).await;
    }
    let url = f.collection("closings");
    let month = format!("{url}&month=2020-02");
    assert_eq!(f.get(&cash, &month, 200).await["checks"]["advances"], 1);
    f.post(&url, &cash, json!({"month":"2020-02"}), 409).await;
    let body = json!({"month":"2020-02","reason":"다음 달 정산 예정"});
    let doc = f.post(&url, &cash, body.clone(), 200).await;
    f.post(&approve(&doc), &c.chair, vote(&doc), 200).await;
    let update = format!("reconciliations/{}/match", text(&bank["id"]));
    f.post(
        &update,
        &cash,
        json!({"revision":1,"action":{"op":"undo","row":0}}),
        200,
    )
    .await;
    f.post(
        &update,
        &cash,
        json!({"revision":2,"action":{"op":"pair","row":0,"entry":entry["entry_id"]}}),
        200,
    )
    .await;
    f.post(&approve(&doc), &c.vice, vote(&doc), 409).await;
    let mut reject = vote(&doc);
    reject["reason"] = json!("통장 대조가 변경되어 재검토 필요");
    f.post(
        &approve(&doc).replace("/approve", "/reject"),
        &c.vice,
        reject,
        200,
    )
    .await;
    assert_eq!(f.get(&cash, &month, 200).await["closed"], false);
    let fresh = f.post(&url, &cash, body, 200).await;
    for token in [&c.chair, &c.vice] {
        f.post(&approve(&fresh), token, vote(&fresh), 200).await;
    }
    f.post(
        &format!("expenses/{}/receipts", text(&extra["expense_id"])),
        &c.lead,
        upload("20000"),
        409,
    )
    .await;
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn missing_original_blocks_even_with_matching_bank() -> Result {
    let c = fixture().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    c.open_ledger(&cash).await;
    let x = c.approved().await;
    f.post(&format!("{x}/receipts"), &c.lead, upload("55000"), 200)
        .await;
    let mut zero = statement("2020-02-29", "0");
    zero["statement"]["rows"][0]["balance"] = json!("-55000");
    zero["statement"]["rows"]
        .as_array_mut()
        .unwrap()
        .push(json!({"date":"2020-02-29","delta":"55000","balance":"0","memo":"환불"}));
    let bank = f
        .post(&f.collection("bank-statements"), &cash, zero, 200)
        .await;
    for row in [0, 1] {
        f.post(
            &format!("reconciliations/{}/match", text(&bank["id"])),
            &cash,
            json!({"revision":row+1,"action":{"op":"missing","row":row,"reason":"상쇄된 거래"}}),
            200,
        )
        .await;
    }
    let url = f.collection("closings");
    let checks = f.get(&cash, &format!("{url}&month=2020-02"), 200).await;
    assert_eq!(checks["checks"]["pending"], 1);
    assert_eq!(checks["checks"]["bank"]["ready"], true);
    f.post(&url, &cash, json!({"month":"2020-02"}), 409).await;
    c.f.finish().await
}

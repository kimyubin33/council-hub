use super::*;

fn history() -> Value {
    let mut balance = 200000;
    let mut rows = vec![];
    for n in 0..120 {
        let delta = [25000, -4500, -3500][n % 3];
        balance += delta;
        let day = time::Date::from_ordinal_date(2026, 60 + n as u16).unwrap();
        rows.push(json!({"date":day.to_string(),"delta":delta.to_string(),"balance":balance.to_string(),"memo":format!("거래 {}",n+1)}));
    }
    json!({"date":"2026-03-01","initial":"200000","verified":"880000","rows":rows})
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn approve_once_then_reconcile_import_and_totals_without_counting_carry_in() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let open = f.collection("openings");
    let ledger = f.collection("ledger");
    let p = history();
    f.post(&open, &c.other, p.clone(), 403).await;
    let mut bad = p.clone();
    bad["rows"][77]["balance"] = json!("1");
    f.post(&open, &cash, bad, 400).await;
    let (one, two) = tokio::join!(
        f.change("POST", &open, &cash, p.clone(), "opening-id", 200),
        f.change("POST", &open, &cash, p.clone(), "opening-id", 200)
    );
    assert_eq!(one, two);
    f.post(&open, &cash, p.clone(), 409).await;
    assert_eq!(f.get(&c.chair, &open, 200).await["request"]["data"], p);
    f.post(&approve(&one), &c.chair, vote(&one), 200).await;
    assert_eq!(f.get(&cash, &ledger, 200).await["opened"], false);
    assert_eq!(f.get(&c.other, &ledger, 200).await["rows"], json!([]));
    f.post(&approve(&one), &c.vice, vote(&one), 200).await;
    let data = f.get(&c.other, &ledger, 200).await;
    assert_eq!(data["opened"], true);
    assert_eq!(data["rows"].as_array().unwrap().len(), 121);
    assert_eq!(data["rows"][0]["balance"], "880000");
    let base = &data["rows"][120];
    assert_eq!(base["income"], "0");
    assert_eq!(base["balance"], "200000");
    let view = f
        .get(&cash, &format!("ledger/{}", text(&base["id"])), 200)
        .await;
    assert_eq!(view["can_reverse"], false);
    f.post(
        &f.collection("ledger/reversals"),
        &peer,
        json!({"entry_id":base["id"],"date":"2026-03-01","reason":"변경 시도"}),
        409,
    )
    .await;
    assert_eq!(
        f.get(&cash, &f.collection("ledger/verify"), 200).await["ok"],
        true
    );
    f.post(&open, &cash, p.clone(), 409).await;
    let report = f
        .get(
            &c.other,
            &format!(
                "{}&from=2026-03-01&to=2026-06-30",
                f.collection("reports/settlement")
            ),
            200,
        )
        .await;
    assert_eq!(report["income"], "1000000");
    assert_eq!(report["expense"], "320000");
    assert_eq!(report["net"], "680000");
    let bank = f.collection("bank-statements");
    let rows = p["rows"].as_array().unwrap();
    // Alternate the two treasurers and reconcile all four statement months.
    for (i, part) in [0..31, 31..61, 61..92, 92..120].into_iter().enumerate() {
        let owner = if i % 2 == 0 { &cash } else { &peer };
        let statement = json!({"statement":{"bank":"가상","columns":{"fields":[0,1,2,3,4],"skip":1},"rows":&rows[part]}});
        f.post(&bank, owner, statement, 200).await;
    }
    let results = f.get(&c.other, &bank, 200).await;
    let months = results["months"].as_array().unwrap();
    assert_eq!(months.len(), 4);
    for (m, (month, count)) in months.iter().zip([
        ("2026-06", 28),
        ("2026-05", 31),
        ("2026-04", 30),
        ("2026-03", 31),
    ]) {
        assert_eq!(m["month"], month);
        assert_eq!(m["paired"], count);
        assert_eq!(m["unpaired"], 0);
        assert_eq!(m["pending"], 0);
        assert_eq!(m["difference"], "0");
    }
    let expected = text(&p["initial"]).parse::<i64>()? + text(&report["net"]).parse::<i64>()?;
    assert_eq!(months[0]["bank_balance"], expected.to_string());
    assert_eq!(months[0]["book_balance"], expected.to_string());
    assert_eq!(months[0]["book_balance"], data["rows"][0]["balance"]);
    c.f.finish().await
}
#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn reapply_after_rejection_and_open_at_zero_without_a_fake_entry() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    let path = f.collection("openings");
    let doc = f.post(&path, &cash, history(), 200).await;
    let mut no = vote(&doc);
    no["reason"] = json!("기초 잔액을 통장 원본과 다시 확인하세요.");
    f.post(
        &approve(&doc).replace("/approve", "/reject"),
        &c.chair,
        no,
        200,
    )
    .await;
    let status = f.get(&cash, &path, 200).await;
    assert_eq!(status["can_request"], true);
    c.open_ledger(&cash).await;
    let book = f.get(&cash, &f.collection("ledger"), 200).await;
    assert_eq!(book["opened"], true);
    assert_eq!(book["rows"], json!([]));
    c.f.finish().await
}

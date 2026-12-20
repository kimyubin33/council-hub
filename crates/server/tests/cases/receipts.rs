use super::*;

#[path = "ledger.rs"]
mod ledger;

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn calendar_advance_and_capture_follow_evidence() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let mut body = c.request();
    body["payment"] = json!("advance");
    body["planned_on"] = json!("2020-02-29");
    let req = f.post(&c.path, &c.lead, body, 200).await;
    for user in [&c.chair, &c.vice] {
        f.post(&approve(&req), user, vote(&req), 200).await;
    }
    let url = format!("{}&month=2020-03", f.collection("events"));
    let list = f.get(&c.lead, &url, 200).await;
    let rows = list["deadlines"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["label"], "증빙 촬영 · 예정일 기준");
    assert_eq!(rows[1]["label"], "선지급 정산 · 예정일 기준");
    assert_eq!(
        rows[1]["start"].as_i64().unwrap() - rows[0]["start"].as_i64().unwrap(),
        11 * 86400
    );
    assert_eq!(f.get(&c.other, &url, 200).await["deadlines"], json!([]));
    f.post(
        &format!("expenses/{}/receipts", text(&req["expense_id"])),
        &c.lead,
        upload("60000"),
        200,
    )
    .await;
    let after = f.get(&c.lead, &url, 200).await;
    assert_eq!(after["deadlines"].as_array().unwrap().len(), 1);
    assert_eq!(after["deadlines"][0]["label"], "선지급 정산");
    c.f.finish().await
}

impl Case {
    async fn open_ledger(&self, cash: &str) {
        self.f.open_at_zero(cash, &self.chair, &self.vice).await;
    }
    async fn approved(&self) -> String {
        let d = self
            .f
            .post(&self.path, &self.lead, self.request(), 200)
            .await;
        for token in [&self.chair, &self.vice] {
            self.f.post(&approve(&d), token, vote(&d), 200).await;
        }
        format!("expenses/{}", text(&d["expense_id"]))
    }
}
fn upload(amount: &str) -> Value {
    json!({"file":{"name":"영수증.pdf","data":"JVBERi0xLjQK"},"electronic":true,
        "spent_on":"2020-02-29","vendor":"매점","amount":amount,"verified":true})
}
fn path(r: &Value, action: &str) -> String {
    format!("receipts/{}/{}", text(&r["id"]), action)
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn treasurer_cannot_confirm_or_post_their_own_receipt() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    c.open_ledger(&cash).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let d = f
        .post(
            &f.collection("budgets/changes"),
            &cash,
            json!({"semester":2,"revision":0,"reason":"총무부 업무",
        "lines":[{"department_id":f.department(0),"name":"준비물","amount":"100000"}]}),
            200,
        )
        .await;
    for token in [&c.chair, &c.vice] {
        f.post(&approve(&d), token, vote(&d), 200).await;
    }
    let mut req = c.request();
    req["department_id"] = json!(f.department(0));
    req["budget_line_id"] = f.get(&cash, &c.path, 200).await["lines"][0]["id"].clone();
    let doc = f.post(&c.path, &cash, req, 200).await;
    for token in [&c.chair, &c.vice] {
        f.post(&approve(&doc), token, vote(&doc), 200).await;
    }
    let x = format!("expenses/{}", text(&doc["expense_id"]));
    let r = f
        .post(&format!("{x}/receipts"), &cash, upload("60000"), 200)
        .await;
    f.post(
        &path(&r, "submit-original"),
        &cash,
        json!({"number":r["number"]}),
        200,
    )
    .await;
    let b = f
        .post(
            &f.collection("binders"),
            &peer,
            json!({"semester":2,"volume":1,"location":"사무실"}),
            200,
        )
        .await;
    let binder = json!({"binder_id":b["id"]});
    f.post(&path(&r, "confirm-original"), &cash, binder.clone(), 403)
        .await;
    f.post(
        &path(&r, "mismatch"),
        &cash,
        json!({"reason":"잘못됨"}),
        403,
    )
    .await;
    f.post(&path(&r, "confirm-original"), &peer, binder, 200)
        .await;
    f.post(
        &format!("{x}/settlement"),
        &cash,
        json!({"actual":"60000"}),
        200,
    )
    .await;
    f.post(&format!("{x}/finalize"), &cash, json!({}), 403)
        .await;
    f.post(&format!("{x}/finalize"), &peer, json!({}), 200)
        .await;
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn duplicates_by_details_can_be_excluded_and_third_check_must_rotate() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let x = c.approved().await;
    let cash = f.sign_in(TREASURER).await;
    c.open_ledger(&cash).await;
    let peer = f.sign_in(TREASURER + 1).await;
    let b = f
        .post(
            &f.collection("binders"),
            &cash,
            json!({"semester":1,"volume":1,"location":"사무실"}),
            200,
        )
        .await;
    let binder = json!({"binder_id":b["id"]});
    for i in 0..3 {
        let r = f
            .post(&format!("{x}/receipts"), &c.lead, upload("20000"), 200)
            .await;
        if i == 0 {
            let mut other = upload("20000");
            other["file"]["data"] = json!("JVBERi0xLjUK");
            let dup = f.post(&format!("{x}/receipts"), &c.lead, other, 200).await;
            assert_eq!(dup["duplicate"], true);
            let path = path(&dup, "exclude");
            f.post(&path, &cash, json!({"reason":"중복 등록"}), 403)
                .await;
            f.post(&path, &c.lead, json!({"reason":"중복 등록"}), 200)
                .await;
        }
        f.post(
            &path(&r, "submit-original"),
            &c.lead,
            json!({"number":r["number"]}),
            200,
        )
        .await;
        let check = path(&r, "confirm-original");
        if i == 2 {
            assert_eq!(
                f.get(&cash, &f.collection("receipts"), 200).await["rotate"],
                true
            );
            f.post(&check, &cash, binder.clone(), 409).await;
            f.post(&check, &peer, binder.clone(), 200).await;
        } else {
            f.post(&check, &cash, binder.clone(), 200).await;
        }
    }
    f.post(
        &format!("{x}/settlement"),
        &c.lead,
        json!({"actual":"60000"}),
        200,
    )
    .await;
    f.post(&format!("{x}/finalize"), &cash, json!({}), 200)
        .await;
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn receipt_delivery_review_post_and_inspect_once() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let x = c.approved().await;
    let cash = f.sign_in(TREASURER).await;
    c.open_ledger(&cash).await;
    let url = format!("{x}/receipts");
    f.post(&url, &c.other, upload("60000"), 403).await;
    let mut bad = upload("60000");
    bad["verified"] = json!(false);
    f.post(&url, &c.lead, bad, 400).await;
    for key in ["all_corners", "sharp"] {
        let mut photo = upload("60000");
        photo["electronic"] = json!(false);
        photo["file"] = json!({"name":"test.jpg","data":"/9j/"});
        photo["sharp"] = json!(true);
        photo["all_corners"] = json!(true);
        photo[key] = json!(false);
        f.post(&url, &c.lead, photo, 400).await;
    }
    let receipt = f
        .change("POST", &url, &c.lead, upload("60000"), "first-receipt", 200)
        .await;
    assert_eq!(
        receipt,
        f.change("POST", &url, &c.lead, upload("60000"), "first-receipt", 200)
            .await
    );
    assert!(text(&receipt["number"]).ends_with("-0001"));
    assert_eq!(receipt["late"], true);
    assert_eq!(
        f.get(&c.lead, &f.collection("me"), 200).await["late_receipts"],
        1
    );
    assert_eq!(
        f.get(&c.other, &f.collection("me"), 200).await["late_receipts"],
        0
    );
    assert_eq!(receipt["duplicate"], false);
    let raw = format!("receipts/{}", text(&receipt["id"]));
    f.get(&c.other, &raw, 403).await;
    assert_eq!(
        f.get(&cash, &raw, 200).await["data"],
        upload("")["file"]["data"]
    );
    let submit = format!("{x}/settlement");
    let post = format!("{x}/finalize");
    f.post(
        &submit,
        &c.lead,
        json!({"actual":"59999","reason":"할인"}),
        400,
    )
    .await;
    f.post(&submit, &c.lead, json!({"actual":"60000"}), 200)
        .await;
    f.post(&post, &cash, json!({}), 409).await;
    let err = sqlx::query(
        "INSERT INTO journal_entries(org_id,entry_date,description,created_by,expense_id,hash)
        SELECT org_id,'2020-02-29','원본 없는 정산',$1,id,sha256('test') FROM expense_requests",
    )
    .bind(f.user(TREASURER).parse::<Uuid>()?)
    .execute(&f.pool)
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.constraint()),
        Some("settlement_required")
    );
    let binder = f
        .post(
            &f.collection("binders"),
            &cash,
            json!({"semester":1,"volume":3,"location":"학생회실 2단"}),
            200,
        )
        .await;
    let check = path(&receipt, "confirm-original");
    let location = json!({"binder_id":binder["id"]});
    f.post(&check, &cash, location.clone(), 409).await;
    f.post(
        &path(&receipt, "submit-original"),
        &c.lead,
        json!({"number":"다른 번호"}),
        400,
    )
    .await;
    f.post(
        &path(&receipt, "submit-original"),
        &c.lead,
        json!({"number":receipt["number"]}),
        200,
    )
    .await;
    f.post(&check, &c.lead, location.clone(), 403).await;
    f.post(&check, &cash, location, 200).await;
    f.post(&post, &c.chair, json!({}), 403).await;
    let (a, b) = tokio::join!(
        f.change("POST", &post, &cash, json!({}), "post-receipt", 200),
        f.change("POST", &post, &cash, json!({}), "post-receipt", 200)
    );
    assert_eq!(a, b);
    assert_eq!(c.reserved().await, "0");
    assert_eq!(
        f.get(&cash, &f.collection("me"), 200).await["late_receipts"],
        0
    );
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "40000"
    );
    f.post(&url, &c.lead, upload("60000"), 409).await;
    let sample = f.collection("inspections");
    f.post(&sample, &cash, json!({"count":1}), 403).await;
    let item = f.post(&sample, &c.chair, json!({"count":1}), 200).await;
    assert_eq!(item["items"][0]["receipt_id"], receipt["id"]);
    let result =
        json!({"inspection_id":item["items"][0]["id"],"matched":false,"note":"재확인 필요"});
    f.post(
        &f.collection("inspections/result"),
        &c.chair,
        result.clone(),
        200,
    )
    .await;
    f.post(&f.collection("inspections/result"), &c.chair, result, 409)
        .await;
    for query in [
        "UPDATE receipts SET vendor='변경'",
        "DELETE FROM receipt_checks",
        "DELETE FROM settlements",
    ] {
        assert!(sqlx::query(query).execute(&f.pool).await.is_err());
    }
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn mismatch_keeps_history_and_loss_and_excess_each_require_two_signatures() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let cash = f.sign_in(TREASURER).await;
    c.open_ledger(&cash).await;
    let x = c.approved().await;
    let url = format!("{x}/receipts");
    let settle = format!("{x}/settlement");
    let post = format!("{x}/finalize");
    let old = f.post(&url, &c.lead, upload("60000"), 200).await;
    f.post(&settle, &c.lead, json!({"actual":"60000"}), 200)
        .await;
    f.post(
        &path(&old, "submit-original"),
        &c.lead,
        json!({"number":old["number"]}),
        200,
    )
    .await;
    f.post(
        &path(&old, "mismatch"),
        &cash,
        json!({"reason":"인쇄 금액 오류"}),
        200,
    )
    .await;
    let r = f.post(&url, &c.lead, upload("70000"), 200).await;
    assert_eq!(r["duplicate"], true);
    assert_ne!(r["number"], old["number"]);
    assert_eq!(
        f.get(&c.lead, &url, 200).await["receipts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    f.post(&settle, &c.lead, json!({"actual":"70000"}), 400)
        .await;
    let extra = f
        .post(
            &settle,
            &c.lead,
            json!({"actual":"70000","reason":"추가 주문"}),
            200,
        )
        .await;
    let loss = f
        .post(
            &path(&r, "lost-report"),
            &c.lead,
            json!({"reason":"이동 중 분실"}),
            200,
        )
        .await;
    for doc in [&loss, &extra] {
        f.post(&approve(doc), &c.chair, vote(doc), 200).await;
    }
    f.post(&post, &cash, json!({}), 409).await;
    f.post(&approve(&extra), &c.vice, vote(&extra), 200).await;
    assert_eq!(c.reserved().await, "70000");
    f.post(&post, &cash, json!({}), 409).await;
    f.post(&approve(&loss), &c.vice, vote(&loss), 200).await;
    let entry = f.post(&post, &cash, json!({}), 200).await;
    let url = format!("ledger/{}", text(&entry["entry_id"]));
    let detail = f.get(&c.other, &url, 200).await;
    let papers = detail["documents"].as_array().unwrap();
    assert_eq!(papers.len(), 3);
    assert_eq!(papers[0]["title"], c.request()["title"]);
    assert!(
        papers
            .iter()
            .all(|p| p["steps"].as_array().unwrap().len() == 2)
    );
    assert_eq!(detail["receipts"][0]["number"], r["number"]);
    assert_eq!(detail["receipts"][0]["lost"], true);
    assert!(detail["receipts"][0]["id"].is_null());
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "30000"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM journal_entries")
            .fetch_one(&f.pool)
            .await?,
        1
    );
    c.f.finish().await
}

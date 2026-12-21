use super::*;

#[path = "android.rs"]
mod android;
#[path = "files.rs"]
mod files;
#[path = "receipts.rs"]
mod receipts;

fn approve(doc: &Value) -> String {
    format!("documents/{}/approve", text(&doc["id"]))
}
fn vote(doc: &Value) -> Value {
    json!({"target":doc["target"]})
}

struct Case {
    f: Fixture,
    lead: String,
    other: String,
    chair: String,
    vice: String,
    line: String,
    path: String,
}
impl Case {
    async fn new() -> Result<Self> {
        let f = Fixture::council().await?;
        let (lead, other, chair, vice) = (
            f.sign_in(PLANNING).await,
            f.sign_in(PR).await,
            f.sign_in(CHAIR).await,
            f.sign_in(VICE).await,
        );
        let doc = f
            .post(
                &f.collection("budgets/changes"),
                &lead,
                json!({"semester":1,"revision":0,"reason":"행사 준비",
            "lines":[{"department_id":f.department(1),"name":"준비물","amount":"100000"}]}),
                200,
            )
            .await;
        for actor in [&chair, &vice] {
            f.post(&approve(&doc), actor, vote(&doc), 200).await;
        }
        let path = f.collection("expenses");
        let data = f.get(&lead, &path, 200).await;
        let line = text(&data["lines"][0]["id"]).into();
        Ok(Self {
            f,
            lead,
            other,
            chair,
            vice,
            line,
            path,
        })
    }
    fn request(&self) -> Value {
        json!({"department_id":self.f.department(1),"title":"행사 물품","planned_on":"2026-05-20","purpose":"행사 진행",
            "budget_line_id":self.line,"items":[{"name":"생수","unit_price":"1,000","quantity":60,"vendor":"학교 매점"}],
            "total":"60000","payment":"card","disclosure":"해당 없음"})
    }
    async fn reserved(&self) -> String {
        let data = self
            .f
            .get(&self.chair, &self.f.collection("budgets"), 200)
            .await;
        text(&data["periods"][0]["reserved"]).to_owned()
    }
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_two_signatures_freeze_details_and_reserve_once() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let mut body = c.request();
    body["quote"] = json!({"name":"물품.pdf","data":"JVBERi0xLjQKJSVFT0YK"});
    let (a, b) = tokio::join!(
        f.change("POST", &c.path, &c.lead, body.clone(), "send", 200),
        f.change("POST", &c.path, &c.lead, body.clone(), "send", 200)
    );
    assert_eq!(a, b);
    let id = text(&a["id"]);
    let version = text(&a["target"]["version"]);
    let detail = f.get(&c.vice, &format!("documents/{id}"), 200).await;
    assert_eq!(detail["kind"], "expense");
    assert_eq!(detail["expense"]["remaining"], "100000");
    assert_eq!(detail["expense"]["amount"], "60000");
    assert_eq!(detail["expense"]["after"], "40000");
    let quote = format!("documents/{id}/quotes/{version}");
    assert_eq!(
        f.get(&c.chair, &quote, 200).await["data"],
        body["quote"]["data"]
    );
    f.get(&c.other, &quote, 404).await;
    let record = f.get(&c.other, &format!("records/{version}"), 200).await;
    assert!(text(&record["body"]).contains("60,000원"));
    assert!(!record.to_string().contains("JVBER"));
    f.post(&approve(&a), &c.lead, vote(&a), 403).await;
    f.post(&approve(&a), &c.vice, vote(&a), 200).await;
    assert_eq!(c.reserved().await, "0");
    for _ in 0..2 {
        f.change("POST", &approve(&a), &c.chair, vote(&a), "final", 200)
            .await;
    }
    assert_eq!(c.reserved().await, "60000");
    let line = f
        .get(&c.lead, &format!("budget-lines/{}", c.line), 200)
        .await;
    assert_eq!(line["holds"][0]["amount"], "60000");
    assert_eq!(line["holds"][0]["description"], "행사 물품");
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["requests"][0]["status"],
        "Approved"
    );
    assert_eq!(
        f.get(&c.lead, &c.path, 200).await["lines"][0]["remaining"],
        "40000"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_log WHERE action='EXPENSE_RESERVED'"
        )
        .fetch_one(&f.pool)
        .await?,
        1
    );
    assert!(
        sqlx::query("UPDATE expense_requests SET amount=1")
            .execute(&f.pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM budget_reservations")
            .execute(&f.pool)
            .await
            .is_err()
    );
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_rechecks_department_totals_dates_attachments_and_balance() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    for actor in [&c.chair, &c.vice, &c.other] {
        f.post(&c.path, actor, c.request(), 403).await;
    }
    let mut forged = c.request();
    forged["department_id"] = json!(f.department(2));
    f.post(&c.path, &c.other, forged, 404).await;
    for (key, value) in [
        ("total", json!("59999")),
        ("purpose", json!("  ")),
        ("planned_on", json!("2026-02-29")),
        ("items", json!([])),
        ("payment", json!("unknown")),
        ("approved", json!(true)),
        ("quote", json!({"name":"fake.pdf","data":"YWJj"})),
    ] {
        let mut data = c.request();
        data[key] = value;
        f.post(&c.path, &c.lead, data, 400).await;
    }
    let mut data = c.request();
    data["items"][0]["quantity"] = json!(101);
    data["total"] = json!("101000");
    let error = f.post(&c.path, &c.lead, data, 422).await;
    assert_eq!(error["error"]["code"], "BUDGET_EXCEEDED");
    assert_eq!(error["error"]["detail"]["remaining"], 100000);
    assert_eq!(f.get(&c.other, &c.path, 200).await["lines"], json!([]));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM expense_requests")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_rejection_resubmits_a_new_version_without_signatures() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let doc = f.post(&c.path, &c.lead, c.request(), 200).await;
    let id = text(&doc["id"]);
    f.post(&approve(&doc), &c.vice, vote(&doc), 200).await;
    f.post(
        &format!("documents/{id}/reject"),
        &c.chair,
        json!({"target":doc["target"],"reason":"수량과 견적 근거를 재검토해 주세요"}),
        200,
    )
    .await;
    assert_eq!(c.reserved().await, "0");
    f.post(&format!("documents/{id}/revise"), &c.lead, vote(&doc), 403)
        .await;
    let mut data = c.request();
    data["revises"] = json!({"document_id":id,"target":doc["target"]});
    data["purpose"] = json!("참여자 60명에게 배부");
    let revised = f.post(&c.path, &c.lead, data.clone(), 200).await;
    assert_eq!(revised["id"], id);
    assert_eq!(revised["number"], 2);
    assert_eq!(revised["decisions"], json!(["Pending", "Pending"]));
    f.post(&c.path, &c.lead, data, 409).await;
    f.post(&approve(&doc), &c.chair, vote(&doc), 409).await;
    for actor in [&c.vice, &c.chair] {
        f.post(&approve(&revised), actor, vote(&revised), 200).await;
    }
    assert_eq!(c.reserved().await, "60000");
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_concurrent_final_votes_cannot_overdraw_the_same_line() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let a = f.post(&c.path, &c.lead, c.request(), 200).await;
    let b = f.post(&c.path, &c.lead, c.request(), 200).await;
    for d in [&a, &b] {
        f.post(&approve(d), &c.chair, vote(d), 200).await;
    }
    let (pa, pb) = (approve(&a), approve(&b));
    let (x, y) = tokio::join!(
        f.send_with_key("POST", &pa, &c.vice, vote(&a), Some("a")),
        f.send_with_key("POST", &pb, &c.vice, vote(&b), Some("b"))
    );
    let mut codes = [x.0, y.0];
    codes.sort();
    assert_eq!(codes, [200, 422]);
    assert_eq!(c.reserved().await, "60000");
    let list = f.get(&c.lead, &c.path, 200).await;
    assert_eq!(
        list["requests"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["status"] == "InReview")
            .count(),
        1
    );
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_rechecks_existing_signer_conflicts_and_rejects_unsigned_reservations() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let doc = f.post(&c.path, &c.lead, c.request(), 200).await;
    f.post(&approve(&doc), &c.chair, vote(&doc), 200).await;
    assert!(
        sqlx::query(
            "INSERT INTO budget_reservations(expense_id,org_id,line_id,amount)
        SELECT id,org_id,line_id,amount FROM expense_requests"
        )
        .execute(&f.pool)
        .await
        .is_err()
    );
    sqlx::query(
        "INSERT INTO document_conflicts(org_id,term_id,document_id,user_id,created_by)
        SELECT org_id,term_id,id,$1,created_by FROM documents WHERE id=$2",
    )
    .bind(f.user(CHAIR).parse::<Uuid>()?)
    .bind(text(&doc["id"]).parse::<Uuid>()?)
    .execute(&f.pool)
    .await?;
    f.post(&approve(&doc), &c.vice, vote(&doc), 409).await;
    assert_eq!(c.reserved().await, "0");
    let detail = f
        .get(&c.lead, &format!("documents/{}", text(&doc["id"])), 200)
        .await;
    assert_eq!(detail["status"], "InReview");
    assert_eq!(detail["decisions"], json!(["Approved", "Pending"]));
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_explicit_delegation_and_exact_balance_are_supported() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let treasurer = f.sign_in(TREASURER).await;
    let mut request = c.request();
    request["items"][0]["quantity"] = json!(100);
    request["total"] = json!(100000);
    let doc = f.post(&c.path, &c.lead, request, 200).await;
    let delegation = f
        .post(
            &f.collection("delegations"),
            &c.chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600}),
            200,
        )
        .await;
    f.post(&approve(&doc), &treasurer, vote(&doc), 403).await;
    f.post(
        &approve(&doc),
        &treasurer,
        json!({"target":doc["target"],"delegation_id":delegation["id"]}),
        200,
    )
    .await;
    f.post(&approve(&doc), &c.vice, vote(&doc), 200).await;
    assert_eq!(c.reserved().await, "100000");
    let error = f.post(&c.path, &c.lead, c.request(), 422).await;
    assert_eq!(error["error"]["detail"]["remaining"], 0);
    c.f.finish().await
}

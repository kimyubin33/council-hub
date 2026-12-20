use super::*;

fn initial(f: &Fixture) -> Value {
    json!({"semester":1,"revision":0,"reason":"개강 행사 준비",
        "lines":[{"department_id":f.department(1),"name":"장소 대여","amount":"200,000원"},
                 {"department_id":f.department(2),"name":"포스터","amount":50000}]})
}
fn approve(doc: &Value) -> String {
    format!("documents/{}/approve", text(&doc["id"]))
}
fn vote(doc: &Value) -> Value {
    json!({"target":doc["target"]})
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn budget_joint_signatures_replay_department_visibility_and_semesters() -> Result {
    let f = Fixture::council().await?;
    let (lead, pr, chair, vice, finance) = (
        f.sign_in(PLANNING).await,
        f.sign_in(PR).await,
        f.sign_in(CHAIR).await,
        f.sign_in(VICE).await,
        f.sign_in(TREASURER).await,
    );
    let (path, list) = (f.collection("budgets/changes"), f.collection("budgets"));
    let body = initial(&f);
    for token in [&pr, &chair, &vice] {
        f.post(&path, token, body.clone(), 403).await;
    }
    let (one, two) = tokio::join!(
        f.change("POST", &path, &lead, body.clone(), "same", 200),
        f.change("POST", &path, &lead, body.clone(), "same", 200)
    );
    assert_eq!(one, two);
    f.post(&path, &finance, body.clone(), 409).await;
    let record = f
        .get(
            &pr,
            &format!("records/{}", text(&one["target"]["version"])),
            200,
        )
        .await;
    assert!(text(&record["body"]).contains("250,000원"));
    assert!(text(&record["body"]).contains("장소 대여"));
    let route = approve(&one);
    f.post(&route, &lead, vote(&one), 403).await;
    f.post(&route, &vice, vote(&one), 200).await;
    let before = f.get(&lead, &list, 200).await;
    assert_eq!(before["periods"][0]["pending"], true);
    assert_eq!(before["periods"][0]["lines"], json!([]));
    assert!(
        sqlx::query(
            "INSERT INTO budgets(org_id,term_id,semester,revision,version_id)
        SELECT org_id,term_id,semester,1,version_id FROM budget_proposals"
        )
        .execute(&f.pool)
        .await
        .is_err()
    );
    for _ in 0..2 {
        f.change("POST", &route, &chair, vote(&one), "finish", 200)
            .await;
    }
    let full = f.get(&finance, &list, 200).await;
    assert_eq!(full["can_propose"], true);
    let p = &full["periods"][0];
    assert_eq!(p["allocated"], "250000");
    assert_eq!(p["remaining"], "250000");
    assert_eq!(p["revision"], 1);
    assert_eq!(p["pending"], false);
    assert_eq!(full["periods"][1]["allocated"], "0");
    let restricted = f.get(&pr, &list, 200).await;
    assert_eq!(restricted["own_only"], true);
    assert_eq!(restricted["can_propose"], false);
    assert_eq!(restricted["departments"], json!([]));
    assert_eq!(restricted["periods"][0]["allocated"], "50000");
    for row in p["lines"].as_array().unwrap() {
        let url = format!("budget-lines/{}", text(&row["id"]));
        let own = row["department_id"] == f.department(2);
        f.get(&pr, &url, if own { 200 } else { 404 }).await;
        f.get(&chair, &format!("{url}?term_id={}", Uuid::now_v7()), 404)
            .await;
        assert_eq!(f.get(&chair, &url, 200).await["entries"], json!([]));
    }
    let mut second = body.clone();
    second["semester"] = json!(2);
    f.post(&path, &finance, body, 409).await;
    f.post(&path, &finance, second, 200).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_log WHERE action='BUDGET_APPLIED'"
        )
        .fetch_one(&f.pool)
        .await?,
        1
    );
    assert!(
        sqlx::query("UPDATE budget_changes SET proposed=1")
            .execute(&f.pool)
            .await
            .is_err()
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn budget_input_limits_immutable_review_and_rejection() -> Result {
    let f = Fixture::council().await?;
    let (lead, chair, vice) = (
        f.sign_in(PLANNING).await,
        f.sign_in(CHAIR).await,
        f.sign_in(VICE).await,
    );
    let path = f.collection("budgets/changes");
    for (field, value) in [
        ("semester", json!(3)),
        ("lines", json!([])),
        ("reason", json!(" ")),
        ("approved", json!(true)),
    ] {
        let mut body = initial(&f);
        body[field] = value;
        f.post(&path, &lead, body, 400).await;
    }
    for (field, value) in [
        ("amount", json!(-1)),
        ("amount", json!("0")),
        ("amount", json!(1.1)),
        ("amount", json!("1,23")),
        ("amount", json!(i64::MAX)),
        ("name", json!(" ")),
        ("department_id", json!(Uuid::now_v7())),
    ] {
        let mut body = initial(&f);
        body["lines"][1][field] = value;
        f.post(&path, &lead, body, 400).await;
    }
    let mut body = initial(&f);
    body["lines"][1] = body["lines"][0].clone();
    f.post(&path, &lead, body, 400).await;
    let first = f.post(&path, &lead, initial(&f), 200).await;
    assert!(
        sqlx::query(
            "INSERT INTO budget_changes SELECT p.org_id,p.term_id,p.semester,p.version_id,l.id,0,50
        FROM budget_proposals p CROSS JOIN budget_lines l ON CONFLICT DO NOTHING"
        )
        .execute(&f.pool)
        .await
        .is_err()
    );
    let id = text(&first["id"]);
    f.post(&approve(&first), &chair, vote(&first), 200).await;
    f.post(
        &format!("documents/{id}/reject"),
        &vice,
        json!({"target":first["target"],"reason":"장소 대여 비용 산정 근거 필요"}),
        200,
    )
    .await;
    f.post(&format!("documents/{id}/revise"), &lead, json!({}), 403)
        .await;
    let again = f.post(&path, &lead, initial(&f), 200).await;
    assert_ne!(first["id"], again["id"]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM budgets")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn budget_amendment_rechecks_commitments_and_shows_actual_spending() -> Result {
    let f = Fixture::council().await?;
    let (cashier, pr, chair, vice) = (
        f.sign_in(TREASURER).await,
        f.sign_in(PR).await,
        f.sign_in(CHAIR).await,
        f.sign_in(VICE).await,
    );
    let (path, list) = (f.collection("budgets/changes"), f.collection("budgets"));
    let first = f.post(&path, &cashier, initial(&f), 200).await;
    f.post(&approve(&first), &chair, vote(&first), 200).await;
    f.post(&approve(&first), &vice, vote(&first), 200).await;
    let mut amendment = json!({"semester":1,"revision":1,"reason":"포스터 수량 조정",
        "lines":[{"department_id":f.department(2),"name":"포스터","amount":15000}]});
    let cut = f.post(&path, &cashier, amendment.clone(), 200).await;
    f.post(&approve(&cut), &vice, vote(&cut), 200).await;
    assert!(
        sqlx::query(
            "INSERT INTO budget_reservations(expense_id,org_id,line_id,amount)
        SELECT uuidv7(),org_id,id,50001 FROM budget_positions WHERE name='포스터'"
        )
        .execute(&f.pool)
        .await
        .is_err()
    );
    let line: Uuid = sqlx::query_scalar("SELECT id FROM budget_positions WHERE name='포스터'")
        .fetch_one(&f.pool)
        .await?;
    let expense=f.post(&f.collection("expenses"),&pr,json!({
        "department_id":f.department(2),"budget_line_id":line,"planned_on":"2026-03-12",
        "title":"포스터 인쇄","purpose":"신입생 행사","payment":"transfer","disclosure":"해당 없음",
        "items":[{"name":"포스터","quantity":10,"unit_price":2000,"vendor":"인쇄소"}],"total":"20000"
    }),200).await;
    f.post(&approve(&expense), &chair, vote(&expense), 200)
        .await;
    f.post(&approve(&expense), &vice, vote(&expense), 200).await;
    f.post(&approve(&cut), &chair, vote(&cut), 409).await;
    let pending = f.get(&pr, &list, 200).await;
    let p = &pending["periods"][0];
    assert_eq!(p["revision"], 1);
    assert_eq!(p["pending"], true);
    assert_eq!(p["remaining"], "30000");
    assert_eq!(p["reserved"], "20000");
    f.post(
        &format!("documents/{}/reject", text(&cut["id"])),
        &chair,
        json!({"target":cut["target"],"reason":"진행 중인 결의 금액을 반영해 주세요"}),
        200,
    )
    .await;
    f.post(&path, &cashier, amendment.clone(), 409).await;
    amendment["lines"][0]["amount"] = json!("30000");
    let revised = f.post(&path, &cashier, amendment, 200).await;
    f.post(&approve(&revised), &vice, vote(&revised), 200).await;
    f.post(&approve(&revised), &chair, vote(&revised), 200)
        .await;
    assert_eq!(
        f.get(&chair, &list, 200).await["periods"][0]["allocated"],
        "230000"
    );
    let x = format!("expenses/{}", text(&expense["expense_id"]));
    let receipt = f
        .post(
            &format!("{x}/receipts"),
            &pr,
            json!({"file":{"name":"인쇄.pdf","data":"JVBERi0xLjQK"},"electronic":true,
                "spent_on":"2026-03-12","vendor":"인쇄소","amount":"18000","verified":true}),
            200,
        )
        .await;
    let r = format!("receipts/{}", text(&receipt["id"]));
    f.post(
        &format!("{r}/submit-original"),
        &pr,
        json!({"number":receipt["number"]}),
        200,
    )
    .await;
    let binder = f
        .post(
            &f.collection("binders"),
            &cashier,
            json!({"semester":1,"volume":1,"location":"학생회실"}),
            200,
        )
        .await;
    f.post(
        &format!("{r}/confirm-original"),
        &cashier,
        json!({"binder_id":binder["id"]}),
        200,
    )
    .await;
    f.post(
        &format!("{x}/settlement"),
        &pr,
        json!({"actual":"18000","reason":"인쇄 할인"}),
        200,
    )
    .await;
    f.open_at_zero(&cashier, &chair, &vice).await;
    f.post(&format!("{x}/finalize"), &cashier, json!({}), 200)
        .await;
    let data = f.get(&pr, &list, 200).await;
    let p = &data["periods"][0];
    assert_eq!(p["revision"], 2);
    assert_eq!(p["reserved"], "0");
    assert_eq!(p["spent"], "18000");
    assert_eq!(p["remaining"], "12000");
    let detail = format!("budget-lines/{line}");
    assert_eq!(f.get(&pr, &detail, 200).await["holds"], json!([]));
    assert_eq!(
        f.get(&pr, &detail, 200).await["entries"][0]["description"],
        "포스터 인쇄"
    );
    sqlx::raw_sql("
        INSERT INTO journal_entries(org_id,entry_date,description,expense_id,created_by,hash,reverses_entry_id)
        SELECT org_id,current_date,'인쇄 취소',expense_id,created_by,sha256('reverse'),id FROM journal_entries;
        INSERT INTO journal_lines(entry_id,account_id,budget_line_id,debit,credit)
        SELECT e.id,l.account_id,l.budget_line_id,l.credit,l.debit FROM journal_entries e JOIN journal_lines l ON l.entry_id=e.reverses_entry_id;
    ").execute(&f.pool).await?;
    assert_eq!(
        f.get(&pr, &detail, 200).await["entries"][0]["amount"],
        "-18000"
    );
    assert_eq!(
        f.get(&pr, &list, 200).await["periods"][0]["remaining"],
        "30000"
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn budget_delegation_requires_a_distinct_author_and_an_explicit_mandate() -> Result {
    let f = Fixture::council().await?;
    let (chair, vice, planner, cashier) = (
        f.sign_in(CHAIR).await,
        f.sign_in(VICE).await,
        f.sign_in(PLANNING).await,
        f.sign_in(TREASURER).await,
    );
    let entry = f
        .post(
            &f.collection("delegations"),
            &chair,
            json!({"mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+3600}),
            200,
        )
        .await;
    let path = f.collection("budgets/changes");
    let doc = f.post(&path, &planner, initial(&f), 200).await;
    f.post(&approve(&doc), &cashier, vote(&doc), 403).await;
    let acting = |doc: &Value| json!({"target":doc["target"],"delegation_id":entry["id"]});
    f.post(&approve(&doc), &cashier, acting(&doc), 200).await;
    f.post(&approve(&doc), &vice, vote(&doc), 200).await;
    let mut second = initial(&f);
    second["semester"] = json!(2);
    let own = f.post(&path, &cashier, second, 200).await;
    f.post(&approve(&own), &cashier, acting(&own), 403).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn budget_rights_rechecked_for_audit_role_revocation_and_archive() -> Result {
    let f = Fixture::council().await?;
    let (lead, chair, vice, pr) = (
        f.sign_in(PLANNING).await,
        f.sign_in(CHAIR).await,
        f.sign_in(VICE).await,
        f.sign_in(PR).await,
    );
    let (path, list) = (f.collection("budgets/changes"), f.collection("budgets"));
    let doc = f.post(&path, &lead, initial(&f), 200).await;
    f.post(&approve(&doc), &chair, vote(&doc), 200).await;
    f.post(&approve(&doc), &vice, vote(&doc), 200).await;
    let mut next = initial(&f);
    next["semester"] = json!(2);
    let another = f.post(&path, &lead, next.clone(), 200).await;
    f.post(&approve(&another), &chair, vote(&another), 200)
        .await;
    let uid = f.user(PR).parse::<Uuid>()?;
    sqlx::query("UPDATE memberships SET role='AUDITOR',department_id=NULL WHERE user_id=$1")
        .bind(uid)
        .execute(&f.pool)
        .await?;
    let audit = f.get(&pr, &list, 200).await;
    assert_eq!(audit["can_propose"], false);
    assert_eq!(audit["periods"][0]["allocated"], "250000");
    let url = format!(
        "budget-lines/{}",
        text(&audit["periods"][0]["lines"][0]["id"])
    );
    f.get(&pr, &url, 200).await;
    f.post(&path, &pr, next.clone(), 403).await;
    sqlx::query("UPDATE memberships SET role='ADMIN' WHERE user_id=$1")
        .bind(uid)
        .execute(&f.pool)
        .await?;
    f.get(&pr, &list, 403).await;
    f.get(&pr, &url, 403).await;
    f.post(&path, &pr, next.clone(), 403).await;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE user_id=$1")
        .bind(f.user(CHAIR).parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    f.post(&approve(&another), &vice, vote(&another), 409).await;
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    let archive = f.get(&lead, &list, 200).await;
    assert_eq!(archive["can_propose"], false);
    assert_eq!(archive["periods"][0]["allocated"], "250000");
    assert_eq!(archive["periods"][1]["allocated"], "0");
    f.post(&path, &lead, next, 403).await;
    f.finish().await
}

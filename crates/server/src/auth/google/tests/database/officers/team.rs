use super::*;
const JOIN: &str = "/api/v1/join-requests";
const MINE: &str = "/api/v1/join-requests/mine";
const END: &str = "/api/v1/enrollment/finish";

async fn activate(app: &App, pool: &PgPool, seed: &Value, role: &str, email: &str) -> String {
    let issued = issue_officer(pool, &request(seed, role, email).to_string())
        .await
        .unwrap();
    let t = app.attempt(None, role, email, 200).await;
    let temp = app.request(CLAIM, None, code(&t, &issued), 200).await;
    let setup = app.request(START, None, token(&temp), 200).await;
    let mut confirm = token(&temp);
    confirm["code"] = json!(
        TOTP::from_url(setup["uri"].as_str().unwrap())
            .unwrap()
            .generate_current()
            .unwrap()
    );
    app.request(FINISH, None, confirm, 200).await["token"]
        .as_str()
        .unwrap()
        .into()
}

async fn post(app: &App, path: String, actor: &str, key: &str, body: Value) -> (u16, Value) {
    let req = Request::post(path)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {actor}"))
        .header("Idempotency-Key", key)
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn form(t: &Value, department: &str) -> Value {
    let d = t["departments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == department)
        .unwrap();
    json!({"name":"시험 신청자","department_id":d["id"],"consent":true,"consent_version":t["consent_version"]})
}
fn decision(seed: &Value, r: &Value) -> String {
    format!(
        "{JOIN}/{}/decision?term_id={}",
        r["id"].as_str().unwrap(),
        seed["term_id"].as_str().unwrap()
    )
}
fn yes() -> Value {
    json!({"action":"approve","version":1})
}
fn no() -> Value {
    json!({"action":"reject","version":1,"reason":"department"})
}
fn ticket(t: &Value) -> Option<&str> {
    t["enrollment"].as_str()
}
async fn apply(app: &App, who: &str, dept: &str) -> (Value, Value) {
    let t = app
        .attempt(None, who, &format!("{who}@gmail.com"), 200)
        .await;
    let r = app.request(JOIN, ticket(&t), form(&t, dept), 200).await;
    assert_eq!(r["state"], "pending");
    (t, r)
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn one_chair_approves_pending_member_without_any_vice() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let t = app.attempt(None, "test", "test@gmail.com", 200).await;
    let mut body = form(&t, "기획부");
    body["consent"] = json!(false);
    app.request(JOIN, ticket(&t), body.clone(), 400).await;
    body["consent"] = json!(true);
    body["role"] = json!("PRESIDENT");
    app.request(JOIN, ticket(&t), body, 400).await;
    let r = app.request(JOIN, ticket(&t), form(&t, "기획부"), 200).await;
    app.request(JOIN, ticket(&t), form(&t, "홍보부"), 409).await;
    app.request("/api/v1/terms", ticket(&t), Value::Null, 401)
        .await;
    app.request(END, ticket(&t), json!({}), 403).await;
    let none: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await?;
    assert_eq!(none, 0);
    let chair = activate(&app, &pool, &seed, "PRESIDENT", LEAD).await;
    let list = format!("{JOIN}?term_id={}", seed["term_id"].as_str().unwrap());
    let hub = format!("/api/v1/hub?term_id={}", seed["term_id"].as_str().unwrap());
    let home = app.request(&hub, Some(&chair), Value::Null, 200).await;
    let notices = home["notices"].as_array().unwrap();
    let notice = notices.iter().find(|n| n["kind"] == "join").unwrap();
    assert!(!notice.to_string().contains("test@gmail.com"));
    assert_eq!(
        app.request(&list, Some(&chair), Value::Null, 200).await["requests"][0]["id"],
        r["id"]
    );
    let path = decision(&seed, &r);
    let result = post(&app, path.clone(), &chair, "chair-1", yes()).await;
    assert_eq!(result.0, 200);
    assert_eq!(
        post(&app, path.clone(), &chair, "chair-1", yes()).await,
        result
    );
    assert_eq!(post(&app, path, &chair, "chair-2", no()).await.0, 409);
    assert_eq!(
        app.request(MINE, ticket(&t), Value::Null, 200).await["state"],
        "approved"
    );
    let member = app.request(END, ticket(&t), json!({}), 200).await;
    let home = app
        .request(&hub, member["token"].as_str(), Value::Null, 200)
        .await;
    assert!(
        !home["notices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "join")
    );
    app.request(END, ticket(&t), json!({}), 401).await;
    app.request(&list, member["token"].as_str(), Value::Null, 403)
        .await;
    let again = app.attempt(None, "test", "test@gmail.com", 200).await;
    assert_eq!(again["user_id"], member["user_id"]);
    sqlx::query("UPDATE memberships SET revoked_at=now() WHERE role='DEPT_LEAD'")
        .execute(&pool)
        .await?;
    app.attempt(None, "test", "test@gmail.com", 401).await;
    app.attempt(None, "different", "test@gmail.com", 401).await;
    cleanup(init, schema, pool).await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn one_decision_and_one_last_seat_under_race() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let chair = activate(&app, &pool, &seed, "PRESIDENT", LEAD).await;
    let vice = activate(&app, &pool, &seed, "VICE_PRESIDENT", VICE).await;
    let (_, first) = apply(&app, "first", "체육부").await;
    let (_, left) = apply(&app, "left", "체육부").await;
    let (_, right) = apply(&app, "right", "체육부").await;
    let (expired, old) = apply(&app, "old", "홍보부").await;
    sqlx::query("UPDATE join_requests SET expires_at=now()-interval '1 day' WHERE subject='old'")
        .execute(&pool)
        .await?;
    assert_eq!(
        app.request(MINE, ticket(&expired), Value::Null, 200).await["state"],
        "expired"
    );
    assert_eq!(
        post(&app, decision(&seed, &old), &chair, "late", yes())
            .await
            .0,
        409
    );
    let next = app
        .request(JOIN, ticket(&expired), form(&expired, "홍보부"), 200)
        .await;
    let path = decision(&seed, &next);
    let (a, b) = tokio::join!(
        post(&app, path.clone(), &chair, "a", yes()),
        post(&app, path, &vice, "b", no())
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [200, 409]);
    assert_eq!(
        post(&app, decision(&seed, &first), &vice, "1", yes())
            .await
            .0,
        200
    );
    let (a, b) = tokio::join!(
        post(&app, decision(&seed, &left), &chair, "2", yes()),
        post(&app, decision(&seed, &right), &vice, "3", yes())
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [200, 409]);
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM memberships m JOIN departments d ON m.department_id=d.id WHERE d.name='체육부'")
        .fetch_one(&pool).await?;
    assert_eq!(count, 2);
    let list = format!("{JOIN}?term_id={}", seed["term_id"].as_str().unwrap());
    let a = app.request(&list, Some(&chair), Value::Null, 200).await;
    let b = app.request(&list, Some(&vice), Value::Null, 200).await;
    assert_eq!(a, b);
    let logout = "/api/v1/enrollment/logout";
    app.request(logout, ticket(&expired), json!({}), 200).await;
    app.request(MINE, ticket(&expired), Value::Null, 401).await;
    cleanup(init, schema, pool).await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn vice_rejects_then_approves_finance_after_cancellation_and_reapplication() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let vice = activate(&app, &pool, &seed, "VICE_PRESIDENT", VICE).await;
    let (t, r) = apply(&app, "money", "홍보부").await;
    let other = app.attempt(None, "other", "other@gmail.com", 200).await;
    let cancel = format!("{JOIN}/{}/cancel", r["id"].as_str().unwrap());
    app.request(&cancel, ticket(&other), json!({}), 409).await;
    assert_eq!(
        app.request(&cancel, ticket(&t), json!({}), 200).await["state"],
        "cancelled"
    );
    assert_eq!(
        post(&app, decision(&seed, &r), &vice, "old", yes()).await.0,
        409
    );
    let r = app.request(JOIN, ticket(&t), form(&t, "기획부"), 200).await;
    assert_eq!(
        post(&app, decision(&seed, &r), &vice, "reject", no())
            .await
            .0,
        200
    );
    assert_eq!(
        app.request(MINE, ticket(&t), Value::Null, 200).await["reason"],
        "department"
    );
    let r = app.request(JOIN, ticket(&t), form(&t, "총무부"), 200).await;
    assert_eq!(r["role"], "TREASURER");
    assert_eq!(
        post(&app, decision(&seed, &r), &vice, "vice-yes", yes())
            .await
            .0,
        200
    );
    let inactive: i64 =
        sqlx::query_scalar("SELECT count(*) FROM accessible_memberships WHERE role='TREASURER'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(inactive, 0);
    let fresh = app.attempt(None, "money", "money@gmail.com", 200).await;
    assert_eq!(fresh["state"], "approved");
    app.request(MINE, ticket(&t), Value::Null, 401).await;
    let setup = app.request(END, ticket(&fresh), json!({}), 200).await;
    assert!(setup.get("token").is_none());
    app.request(END, ticket(&fresh), json!({"code":"bad"}), 400)
        .await;
    let code = TOTP::from_url(setup["uri"].as_str().unwrap())?.generate_current()?;
    let login = app
        .request(END, ticket(&fresh), json!({"code":code}), 200)
        .await;
    assert!(login["token"].is_string());
    let next = app.attempt(None, "money", "money@gmail.com", 200).await;
    assert_eq!(next["totp_required"], true);
    let delegate = json!({"mode":"schedule","delegate":login["user_id"],"ends_at":jsonwebtoken::get_current_timestamp()+3600});
    let path = format!(
        "/api/v1/delegations?term_id={}",
        seed["term_id"].as_str().unwrap()
    );
    assert_eq!(post(&app, path, &vice, "delegate", delegate).await.0, 200);
    let (_, wait) = apply(&app, "wait", "체육부").await;
    assert_ne!(
        post(&app, decision(&seed, &wait), &vice, "blocked", yes())
            .await
            .0,
        200
    );
    cleanup(init, schema, pool).await
}

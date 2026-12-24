use super::*;
use crate::issue_officer;
use totp_rs::TOTP;
mod team;

const CLAIM: &str = "/api/v1/enrollment/officer-code";
const START: &str = "/api/v1/enrollment/totp/start";
const FINISH: &str = "/api/v1/enrollment/totp/confirm";
const LEAD: &str = "chair@gmail.com";
const VICE: &str = "vice@gmail.com";
type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn setup(pool: &PgPool, existing: bool) -> (App, Value) {
    let key = crate::TotpKey::from_hex(&"9f".repeat(32)).unwrap();
    let data = if existing {
        crate::seed_dev(pool, &key).await.unwrap()
    } else {
        crate::officer_trial(pool).await.unwrap()
    };
    let (google, token) = mock_google().await;
    (
        App {
            org: serde_json::from_value(data["org_id"].clone()).unwrap(),
            token,
            router: crate::router_with_key(Some(pool.clone()), Some(key)).layer(Extension(google)),
        },
        data,
    )
}

fn request(seed: &Value, role: &str, email: &str) -> Value {
    json!({"org_id":seed["org_id"],"term_id":seed["term_id"],"role":role,"email":email,"name":"시험 임원"})
}
fn code(ticket: &Value, issued: &Value) -> Value {
    json!({"enrollment":ticket["enrollment"],"code":issued["code"],"consent":true})
}
fn token(ticket: &Value) -> Value {
    json!({"enrollment":ticket["enrollment"]})
}

async fn cleanup(init: PgPool, schema: String, pool: PgPool) -> TestResult {
    let errors: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_chain_errors")
        .fetch_one(&pool)
        .await?;
    assert_eq!(errors, 0);
    pool.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&init)
        .await?;
    init.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn two_officers_enroll_independently_and_relogin_with_totp() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let req = request(&seed, "PRESIDENT", LEAD);
    let chair = issue_officer(&pool, &req.to_string()).await.unwrap();
    assert_eq!(chair["code"].as_str().unwrap().len(), 16);
    assert!(
        issue_officer(&pool, &request(&seed, "VICE_PRESIDENT", LEAD).to_string())
            .await
            .is_err()
    );
    let vice = issue_officer(&pool, &request(&seed, "VICE_PRESIDENT", VICE).to_string())
        .await
        .unwrap();
    assert_ne!(chair["code"], vice["code"]);
    let stranger = app.attempt(None, "wrong", "other@gmail.com", 200).await;
    assert_eq!(stranger["state"], "new");
    assert!(stranger.get("officer").is_none() && stranger.get("token").is_none());
    let t = app.attempt(None, "c", LEAD, 200).await;
    assert_eq!(t["code_required"], true);
    assert!(t.get("token").is_none());
    app.request(START, None, token(&t), 401).await;
    app.request(CLAIM, None, code(&t, &vice), 401).await;
    let mut no = code(&t, &chair);
    no["consent"] = json!(false);
    app.request(CLAIM, None, no, 400).await;
    app.request(
        "/api/v1/sessions",
        t["enrollment"].as_str(),
        Value::Null,
        401,
    )
    .await;
    let proof = code(&t, &chair);
    let first = app.request(CLAIM, None, proof.clone(), 200).await;
    app.request(CLAIM, None, proof, 401).await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await?;
    assert_eq!(before, 0);
    let old = app.request(START, None, token(&first), 200).await;
    app.attempt(None, "different", LEAD, 401).await;
    let resumed = app.attempt(None, "c", LEAD, 200).await;
    assert_eq!(resumed["code_required"], false);
    app.request(START, None, token(&first), 401).await;
    let setup = app.request(START, None, token(&resumed), 200).await;
    assert_ne!(setup["uri"], old["uri"]);
    let authenticator = TOTP::from_url(setup["uri"].as_str().unwrap())?;
    let mut confirm = token(&resumed);
    confirm["code"] = json!("bad");
    app.request(FINISH, None, confirm.clone(), 401).await;
    let used = authenticator.generate_current()?;
    confirm["code"] = json!(used);
    let logged = app.request(FINISH, None, confirm.clone(), 200).await;
    assert!(logged["token"].is_string());
    app.request(FINISH, None, confirm, 401).await;
    let mut re = req.clone();
    re["reissue"] = json!(true);
    assert!(issue_officer(&pool, &re.to_string()).await.is_err());
    let next = app.attempt(None, "c", LEAD, 200).await;
    assert_eq!(next["totp_required"], true);
    assert!(next.get("enrollment").is_none() && next.get("token").is_none());
    let fail = json!({"challenge":next["challenge"],"code":used});
    app.request("/api/v1/auth/totp", None, fail, 401).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let ok = json!({"challenge":next["challenge"],"code":authenticator.generate(now+30)});
    let login = app.request("/api/v1/auth/totp", None, ok, 200).await;
    assert_eq!(login["user_id"], logged["user_id"]);
    let vt = app.attempt(None, "v", VICE, 200).await;
    assert_eq!(vt["role"], "VICE_PRESIDENT");
    let consumed = app.request(CLAIM, None, code(&vt, &vice), 200).await;
    let vsetup = app.request(START, None, token(&consumed), 200).await;
    let mut second = token(&consumed);
    second["code"] = json!(TOTP::from_url(vsetup["uri"].as_str().unwrap())?.generate_current()?);
    let other = app.request(FINISH, None, second, 200).await;
    assert_ne!(other["user_id"], logged["user_id"]);
    let active:i64=sqlx::query_scalar("SELECT count(*) FROM current_google_officers o JOIN users u ON u.id=o.user_id WHERE u.password_hash IS NULL").fetch_one(&pool).await?;
    assert_eq!(active, 2);
    cleanup(init, schema, pool).await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn existing_officer_keeps_identity_and_authenticator() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, true).await;
    let old = &seed["accounts"][0];
    let email = old["email"].as_str().unwrap();
    let previous = app.session(&pool, email, true).await;
    let mut req = request(&seed, "PRESIDENT", email);
    req["google_subject"] = json!("approved-external");
    let issue = issue_officer(&pool, &req.to_string()).await.unwrap();
    app.attempt(None, "different", email, 401).await;
    let t = app.attempt(None, "approved-external", email, 200).await;
    assert_eq!(t["password_required"], true);
    let mut claim = code(&t, &issue);
    app.request(CLAIM, None, claim.clone(), 401).await;
    claim["password"] = old["password"].clone();
    let turn = app.request(CLAIM, None, claim, 200).await;
    let setup = app.request(START, None, token(&turn), 200).await;
    assert!(setup["uri"].is_null());
    let mut confirm = token(&turn);
    confirm["code"] =
        json!(TOTP::from_url(old["otpauth_url"].as_str().unwrap())?.generate_current()?);
    let login = app.request(FINISH, None, confirm, 200).await;
    assert_eq!(login["user_id"], old["user_id"]);
    app.request("/api/v1/sessions", Some(&previous), Value::Null, 401)
        .await;
    app.request(
        "/api/v1/auth/login",
        None,
        json!({"org_id":app.org,"device_name":"test",
        "email":email,"password":old["password"]}),
        401,
    )
    .await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM memberships WHERE role='PRESIDENT'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(count, 1);
    let next = app.attempt(None, "approved-external", email, 200).await;
    assert_eq!(next["totp_required"], true);
    cleanup(init, schema, pool).await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn reissue_expiry_wrong_term_and_lockout() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let mut r = request(&seed, "PRESIDENT", LEAD);
    let mut wrong = r.clone();
    wrong["role"] = json!("ADMIN");
    assert!(issue_officer(&pool, &wrong.to_string()).await.is_err());
    let first = issue_officer(&pool, &r.to_string()).await.unwrap();
    let t = app.attempt(None, "c", LEAD, 200).await;
    sqlx::query("UPDATE officer_enrollments SET expires_at=now()-interval '1 minute'")
        .execute(&pool)
        .await?;
    app.request(CLAIM, None, code(&t, &first), 401).await;
    r["reissue"] = json!(true);
    let issued = issue_officer(&pool, &r.to_string()).await.unwrap();
    let current = app.attempt(None, "c", LEAD, 200).await;
    app.request(CLAIM, None, code(&current, &first), 401).await;
    let claim = app.request(CLAIM, None, code(&current, &issued), 200).await;
    app.request(START, None, token(&claim), 200).await;
    let replacement = issue_officer(&pool, &r.to_string()).await.unwrap();
    app.request(START, None, token(&claim), 401).await;
    let renewed = app.attempt(None, "c", LEAD, 200).await;
    app.request(CLAIM, None, code(&renewed, &issued), 401).await;
    let consumed = app
        .request(CLAIM, None, code(&renewed, &replacement), 200)
        .await;
    sqlx::query("UPDATE officer_enrollments SET pending_until=now()-interval '1 second' WHERE revoked_at IS NULL").execute(&pool).await?;
    app.request(START, None, token(&consumed), 401).await;
    app.attempt(None, "c", LEAD, 401).await;
    let last = issue_officer(&pool, &r.to_string()).await.unwrap();
    let auth = app.attempt(None, "c", LEAD, 200).await;
    for _ in 0..3 {
        app.request(CLAIM, None, code(&auth, &first), 401).await;
    }
    let again = app.attempt(None, "c", LEAD, 200).await;
    app.request(CLAIM, None, code(&again, &last), 403).await;
    sqlx::query("UPDATE officer_attempts SET until_at=now()-interval '1 second'")
        .execute(&pool)
        .await?;
    let ok = app.request(CLAIM, None, code(&again, &last), 200).await;
    sqlx::query("UPDATE terms SET closed_at=now()")
        .execute(&pool)
        .await?;
    app.request(START, None, token(&ok), 401).await;
    app.attempt(None, "c", LEAD, 401).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await?;
    assert_eq!(count, 0);
    cleanup(init, schema, pool).await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn concurrent_redemption_has_one_winner_and_resume_cannot_extend_expiry() -> TestResult {
    let (init, schema, pool) = database().await?;
    let (app, seed) = setup(&pool, false).await;
    let req = request(&seed, "PRESIDENT", LEAD);
    let issued = issue_officer(&pool, &req.to_string()).await.unwrap();
    let t = app.attempt(None, "c", LEAD, 200).await;
    let both = || {
        let req = Request::post(CLAIM)
            .header("content-type", "application/json")
            .body(Body::from(code(&t, &issued).to_string()))
            .unwrap();
        app.router.clone().oneshot(req)
    };
    let (a, b) = tokio::join!(both(), both());
    let mut statuses = [a?.status().as_u16(), b?.status().as_u16()];
    statuses.sort();
    assert_eq!(statuses, [200, 401]);
    sqlx::query(
        "UPDATE officer_enrollments SET pending_until=clock_timestamp()+interval '55 seconds'",
    )
    .execute(&pool)
    .await?;
    let resumed = app.attempt(None, "c", LEAD, 200).await;
    assert!((1..=55).contains(&resumed["expires_in"].as_i64().unwrap()));
    let setup = app.request(START, None, token(&resumed), 200).await;
    assert!((1..=55).contains(&setup["expires_in"].as_i64().unwrap()));
    cleanup(init, schema, pool).await
}

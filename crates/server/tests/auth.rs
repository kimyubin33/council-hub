//! Opt-in tests. Each test owns a freshly generated PostgreSQL schema.
#![allow(clippy::unwrap_used)]

#[path = "cases/access.rs"]
mod access;
#[path = "cases/approval.rs"]
mod approval;
#[path = "cases/seed.rs"]
mod seed;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use server::{TotpKey, bootstrap_dev, router_with_key};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::{SystemTime, UNIX_EPOCH};
use totp_rs::TOTP;
use tower::ServiceExt;
use uuid::Uuid;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const PASSWORD: &str = "가나다라마바사아자차";

struct Fixture {
    app: Router,
    pool: PgPool,
    schema: String,
    seed: Value,
}

impl Fixture {
    async fn start() -> Result<Self> {
        let mut fixture = Self::empty().await?;
        fixture.seed = bootstrap_dev(&fixture.pool).await.unwrap();
        Ok(fixture)
    }

    async fn empty() -> Result<Self> {
        let url = std::env::var("TEST_DATABASE_URL")?;
        let schema = format!("auth_{}", Uuid::now_v7().simple());
        let init = PgPool::connect(&url).await?;
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&init)
            .await?;
        init.close().await;
        let search_path = format!("SET search_path TO {schema}");
        let pool = PgPoolOptions::new()
            .after_connect(move |conn, _| {
                let sql = search_path.clone();
                Box::pin(async move {
                    sqlx::query(&sql).execute(conn).await?;
                    Ok(())
                })
            })
            .connect(&url)
            .await?;
        db::MIGRATOR.run(&pool).await?;
        let app = router_with_key(
            Some(pool.clone()),
            Some(TotpKey::from_hex(&"9f".repeat(32))?),
        );
        Ok(Self {
            app,
            pool,
            schema,
            seed: Value::Null,
        })
    }

    async fn finish(self) -> Result {
        let errors: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_chain_errors")
            .fetch_one(&self.pool)
            .await?;
        assert_eq!(errors, 0);
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.pool)
            .await?;
        self.pool.close().await;
        Ok(())
    }

    async fn send(&self, method: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
        self.send_with_key(method, path, token, body, None).await
    }

    async fn send_with_key(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
        key: Option<&str>,
    ) -> (u16, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1/{path}"))
            .header("content-type", "application/json");
        if !token.is_empty() {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        if let Some(key) = key {
            request = request.header("idempotency-key", key);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let status = response.status().as_u16();
        let value: Value = serde_json::from_slice(
            &to_bytes(response.into_body(), 4 * 1024 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        if status >= 400 {
            assert!(value["error"]["code"].is_string(), "{path}");
            assert!(!value.to_string().contains(PASSWORD));
        }
        (status, value)
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
        status: u16,
    ) -> Value {
        let (actual, response) = self.send(method, path, token, body).await;
        assert_eq!(
            actual, status,
            "{method} {path} {:?}",
            response["error"]["code"]
        );
        response
    }

    async fn accept(&self, invite: &Value, code: Option<&str>, status: u16) -> Value {
        self.request(
            "POST",
            &invite_path(invite, "accept"),
            "",
            acceptance(invite, code),
            status,
        )
        .await
    }

    async fn login(&self, invite: &Value, device: &str, password: &str, status: u16) -> Value {
        self.request(
            "POST",
            "auth/login",
            "",
            json!({"org_id":invite["org_id"],"email":invite["email"],
            "password":password,"device_name":device}),
            status,
        )
        .await
    }

    async fn enroll(&self, invite: &Value) -> TOTP {
        let setup = self
            .request(
                "POST",
                &invite_path(invite, "totp"),
                "",
                json!({"token":invite["token"]}),
                200,
            )
            .await;
        TOTP::from_url(text(&setup["otpauth_url"])).unwrap()
    }

    async fn confirm(&self, challenge: &Value, code: &str, status: u16) -> Value {
        self.request(
            "POST",
            "auth/totp",
            "",
            json!({"challenge":challenge["challenge"],"code":code}),
            status,
        )
        .await
    }

    async fn signup(&self, index: usize) -> String {
        let invitation = &self.seed["invites"][index];
        let login = if index == 0 {
            self.accept(invitation, None, 200).await;
            self.login(invitation, "PC", PASSWORD, 200).await
        } else {
            let auth = self.enroll(invitation).await;
            self.accept(invitation, Some(&auth.generate(now())), 200)
                .await;
            let challenge = self.login(invitation, "PC", PASSWORD, 200).await;
            self.confirm(&challenge, &auth.generate(now() + 30), 200)
                .await
        };
        text(&login["token"]).to_owned()
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
fn invite_path(invite: &Value, action: &str) -> String {
    format!("invites/{}/{action}", text(&invite["invite_id"]))
}

fn acceptance(invite: &Value, code: Option<&str>) -> Value {
    json!({"name":"시험 사용자","token":invite["token"],"password":PASSWORD,
        "privacy_consent":true,"totp_code":code})
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn invitation_needs_two_current_officers_and_can_only_be_used_once() -> Result {
    let f = Fixture::start().await?;
    assert!(bootstrap_dev(&f.pool).await.is_err());
    let admin = f.signup(0).await;
    let chair = f.signup(1).await;
    let vice = f.signup(2).await;
    let proposal = json!({"term_id":f.seed["term_id"],"role":"TREASURER","email":"Member@Example.test",
        "department_id":f.seed["departments"][0]["department_id"]});
    f.request("POST", "invites", &chair, proposal.clone(), 403)
        .await;
    let invite = f
        .request("POST", "invites", &admin, proposal.clone(), 200)
        .await;
    assert_eq!(invite["email"], "member@example.test");
    f.request("POST", "invites", &admin, proposal, 409).await;
    let list = f.request("GET", "invites", &chair, Value::Null, 200).await;
    assert_eq!(list["invites"][0]["invite_id"], invite["invite_id"]);
    assert!(!list.to_string().contains(text(&invite["token"])));
    let approve = invite_path(&invite, "approve");
    f.request("POST", &approve, &admin, Value::Null, 403).await;
    assert_eq!(
        f.request("POST", &approve, &chair, Value::Null, 200).await["approved"],
        false
    );
    f.accept(&invite, None, 403).await;
    f.request("POST", &approve, &chair, Value::Null, 409).await;
    assert_eq!(
        f.request("POST", &approve, &vice, Value::Null, 200).await["approved"],
        true
    );
    f.accept(&invite, None, 400).await;
    let authenticator = f.enroll(&invite).await;
    let accept = invite_path(&invite, "accept");
    let mut forged = acceptance(&invite, Some("111111"));
    forged["role"] = json!("ADMIN");
    f.request("POST", &accept, "", forged, 400).await;
    let body = acceptance(&invite, Some(&authenticator.generate(now())));
    let (a, b) = tokio::join!(
        f.send("POST", &accept, "", body.clone()),
        f.send("POST", &accept, "", body)
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [200, 401]);
    let role: String = sqlx::query_scalar(
        "SELECT m.role FROM memberships m JOIN users u ON u.id=m.user_id
        WHERE u.email='member@example.test'",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(role, "TREASURER");
    f.accept(&invite, None, 401).await;
    let challenge = f.login(&invite, "PC", PASSWORD, 200).await;
    let new_account = f
        .confirm(&challenge, &authenticator.generate(now() + 30), 200)
        .await;
    f.request(
        "GET",
        "invites",
        text(&new_account["token"]),
        Value::Null,
        403,
    )
    .await;

    // Prior approval is not sufficient after an officer loses their mandate.
    let next = f
        .request(
            "POST",
            "invites",
            &admin,
            json!({
                "term_id":f.seed["term_id"],"role":"AUDITOR","email":"audit@example.test"
            }),
            200,
        )
        .await;
    let endpoint = invite_path(&next, "approve");
    f.request("POST", &endpoint, &chair, Value::Null, 200).await;
    f.request("POST", &endpoint, &vice, Value::Null, 200).await;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE role='VICE_PRESIDENT'")
        .execute(&f.pool)
        .await?;
    f.accept(&next, None, 403).await;
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    f.request("GET", "sessions", &admin, Value::Null, 401).await;
    f.accept(&next, None, 401).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn enrollment_and_login_require_fresh_codes_and_single_use_challenges() -> Result {
    let f = Fixture::start().await?;
    let invite = &f.seed["invites"][1];
    f.accept(invite, None, 400).await;
    let auth = f.enroll(invite).await;
    let setup = auth.generate(now());
    f.accept(invite, Some(&setup), 200).await;
    let challenge = f.login(invite, "mobile", PASSWORD, 200).await;
    assert!(challenge["token"].is_null());
    f.request(
        "GET",
        "sessions",
        text(&challenge["challenge"]),
        Value::Null,
        401,
    )
    .await;
    f.confirm(&challenge, &setup, 401).await;
    sqlx::query("UPDATE login_challenges SET expires_at=now()-interval '1 minute'")
        .execute(&f.pool)
        .await?;
    f.confirm(&challenge, &auth.generate(now() + 30), 401).await;
    let fresh = f.login(invite, "mobile", PASSWORD, 200).await;
    let code = auth.generate(now() + 30);
    let (a, b) = tokio::join!(
        f.send(
            "POST",
            "auth/totp",
            "",
            json!({"challenge":fresh["challenge"],"code":code})
        ),
        f.send(
            "POST",
            "auth/totp",
            "",
            json!({"challenge":fresh["challenge"],"code":code})
        )
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [200, 401]);
    let again = f.login(invite, "PC", PASSWORD, 200).await;
    f.confirm(&again, &code, 401).await;
    let stored: (i64, bool) =
        sqlx::query_as("SELECT count(*),bool_and(totp_verified) FROM sessions")
            .fetch_one(&f.pool)
            .await?;
    assert_eq!(stored, (1, true));
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn consent_password_lockout_and_recovery() -> Result {
    let f = Fixture::start().await?;
    let invite = &f.seed["invites"][0];
    let mut body = acceptance(invite, None);
    let path = invite_path(invite, "accept");
    body["privacy_consent"] = json!(false);
    f.request("POST", &path, "", body.clone(), 400).await;
    body["privacy_consent"] = json!(true);
    body["password"] = json!("가나다라마바사아자");
    f.request("POST", &path, "", body, 400).await;
    let mut tampered = invite.clone();
    tampered["token"] = json!("not-the-invitation");
    f.accept(&tampered, None, 401).await;
    f.accept(invite, None, 200).await;
    for _ in 0..3 {
        f.login(invite, "PC", "incorrect", 401).await;
    }
    tokio::join!(
        f.login(invite, "PC", "incorrect", 401),
        f.login(invite, "PC", "incorrect", 401)
    );
    let locked = f.login(invite, "PC", PASSWORD, 401).await;
    let unknown = f
        .login(
            &json!({"org_id":invite["org_id"],"email":"missing@example.test"}),
            "PC",
            PASSWORD,
            401,
        )
        .await;
    assert_eq!(locked, unknown);
    let minutes: i32 = sqlx::query_scalar(
        "SELECT ceil(extract(epoch FROM locked_until-now())/60)::int FROM users",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(minutes, 15);
    sqlx::query("UPDATE users SET locked_until=now()-interval '1 second'")
        .execute(&f.pool)
        .await?;
    let login = f.login(invite, "PC", PASSWORD, 200).await;
    let ok: bool = sqlx::query_scalar(
        "SELECT password_hash LIKE '$argon2id$%' AND privacy_consented_at IS NOT NULL
        AND failed_attempts=0 AND locked_until IS NULL FROM users",
    )
    .fetch_one(&f.pool)
    .await?;
    assert!(ok);
    let hashed: bool =
        sqlx::query_scalar("SELECT token_hash=sha256(convert_to($1,'UTF8')) FROM sessions")
            .bind(text(&login["token"]))
            .fetch_one(&f.pool)
            .await?;
    assert!(hashed);
    let hash_invite:bool=sqlx::query_scalar("SELECT token_hash=sha256(convert_to($1,'UTF8')) FROM invites WHERE email='admin@example.test'")
        .bind(text(&invite["token"])).fetch_one(&f.pool).await?;
    assert!(hash_invite);
    let log: String = sqlx::query_scalar("SELECT jsonb_agg(a)::text FROM audit_log a")
        .fetch_one(&f.pool)
        .await?;
    assert!(log.contains("LOGIN_LOCKED"));
    for secret in [
        PASSWORD,
        text(&login["token"]),
        text(&invite["token"]),
        "admin@example.test",
        "$argon2id$",
    ] {
        assert!(!log.contains(secret));
    }
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn devices_are_private_revocable_and_expire_after_inactivity() -> Result {
    let f = Fixture::start().await?;
    let first = f.signup(0).await;
    let second = f.login(&f.seed["invites"][0], "phone", PASSWORD, 200).await;
    let other = f.signup(1).await;
    let list = f.request("GET", "sessions", &first, Value::Null, 200).await;
    let rows = list["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row["session_id"] == second["session_id"] && row["new_login"] == true)
    );
    assert!(!list.to_string().contains("token"));
    let body = json!({"session_id":second["session_id"]});
    f.request("DELETE", "sessions", &other, body.clone(), 404)
        .await;
    f.request("DELETE", "sessions", &first, body, 200).await;
    f.request("GET", "sessions", text(&second["token"]), Value::Null, 401)
        .await;
    assert_eq!(
        f.request("GET", "sessions", &first, Value::Null, 200).await["sessions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    f.request("POST", "auth/logout", &first, Value::Null, 200)
        .await;
    f.request("GET", "sessions", &first, Value::Null, 401).await;
    sqlx::query("UPDATE sessions SET created_at=now()-interval '31 days',last_used_at=now()-interval '30 days'
        WHERE revoked_at IS NULL").execute(&f.pool).await?;
    f.request("GET", "sessions", &other, Value::Null, 401).await;
    let latest = f.login(&f.seed["invites"][0], "PC", PASSWORD, 200).await;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE role='ADMIN'")
        .execute(&f.pool)
        .await?;
    f.request("GET", "sessions", text(&latest["token"]), Value::Null, 401)
        .await;
    f.login(&f.seed["invites"][0], "PC", PASSWORD, 401).await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn optional_totp_is_enforced_after_enrollment_and_lock_invalidates_challenge() -> Result {
    let f = Fixture::start().await?;
    let invite = &f.seed["invites"][0];
    let auth = f.enroll(invite).await;
    f.accept(invite, None, 400).await;
    f.accept(invite, Some(&auth.generate(now())), 200).await;
    let mut challenge = f.login(invite, "PC", PASSWORD, 200).await;
    for n in 0..5 {
        if n == 3 {
            challenge = f.login(invite, "PC", PASSWORD, 200).await;
        }
        f.confirm(&challenge, "invalid", 401).await;
    }
    f.confirm(&challenge, &auth.generate(now() + 30), 401).await;
    f.login(invite, "PC", PASSWORD, 401).await;
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM sessions),(SELECT count(*) FROM login_challenges)",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(counts, (0, 0));
    sqlx::query("UPDATE invites SET expires_at=now()-interval '1 hour' WHERE accepted_at IS NULL")
        .execute(&f.pool)
        .await?;
    f.accept(&f.seed["invites"][2], None, 401).await;
    f.finish().await
}

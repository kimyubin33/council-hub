use super::*;
use crate::auth::sessions;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt;
mod officers;

struct App {
    router: Router,
    token: Arc<Mutex<String>>,
    org: Uuid,
}
impl App {
    async fn request(&self, path: &str, session: Option<&str>, body: Value, status: u16) -> Value {
        let mut builder = Request::builder().uri(if path.starts_with("/api/v1/") {
            path.to_owned()
        } else {
            format!("/api/v1/auth/google{path}")
        });
        if !body.is_null() {
            builder = builder
                .method("POST")
                .header("Content-Type", "application/json")
        }
        if let Some(s) = session {
            builder = builder.header("Authorization", format!("Bearer {s}"))
        }
        let req = builder
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), status, "{path}");
        serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap()
    }
    async fn attempt(
        &self,
        session: Option<&str>,
        subject: &str,
        email: &str,
        status: u16,
    ) -> Value {
        let base = if session.is_some() { "/link" } else { "" };
        let verifier = crypto::token().unwrap();
        let start = self
            .request(
                &format!("{base}/start"),
                session,
                json!({
                    "org_id":self.org,"device_name":"desktop","port":24862,
                    "code_challenge":BASE64URL_NOPAD.encode(&crypto::fingerprint(&verifier))
                }),
                200,
            )
            .await;
        assert_eq!(start["client_id"], CLIENT);
        let mut data = claims(start["nonce"].as_str().unwrap());
        data["email"] = json!(email);
        data["sub"] = json!(subject);
        *self.token.lock().await = signed(&data);
        self.request(
            &format!("{base}/verify"),
            session,
            json!({
                "attempt":start["attempt"],"code":"fixture","code_verifier":verifier
            }),
            status,
        )
        .await
    }
    async fn session(&self, pool: &PgPool, email: &str, totp: bool) -> String {
        let uid: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE org_id=$1 AND email=$2")
            .bind(self.org)
            .bind(email)
            .fetch_one(pool)
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        let Json(login) = sessions::issue(&mut tx, self.org, uid, "desktop", totp)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        login["token"].as_str().unwrap().to_owned()
    }
}

async fn database() -> Result<(PgPool, String, PgPool), Box<dyn std::error::Error>> {
    let url = std::env::var("TEST_DATABASE_URL")?;
    let schema = format!("google_{}", Uuid::now_v7().simple());
    let init = PgPool::connect(&url).await?;
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&init)
        .await?;
    let path = format!("SET search_path TO {schema}");
    let pool = PgPoolOptions::new()
        .after_connect(move |conn, _| {
            let sql = path.clone();
            Box::pin(async move {
                sqlx::query(&sql).execute(conn).await?;
                Ok(())
            })
        })
        .connect(&url)
        .await?;
    db::MIGRATOR.run(&pool).await?;
    Ok((init, schema, pool))
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn explicit_link_preserves_membership_and_two_factor()
-> Result<(), Box<dyn std::error::Error>> {
    let (init, schema, pool) = database().await?;
    let key = crate::TotpKey::from_hex(&"9f".repeat(32))?;
    let seed = crate::seed_dev(&pool, &key).await.unwrap();
    let (google, token) = mock_google().await;
    let mut app = App {
        router: crate::router_with_key(Some(pool.clone()), Some(key)),
        token,
        org: serde_json::from_value(seed["org_id"].clone())?,
    };
    assert_eq!(
        app.request("", None, Value::Null, 200).await["enabled"],
        false
    );
    app.router = app.router.layer(Extension(google));
    assert_eq!(
        app.request("", None, Value::Null, 200).await["enabled"],
        true
    );
    let email = "planning1@example.test";
    app.attempt(None, "plan", email, 401).await;
    let session = app.session(&pool, email, false).await;
    let link = Some(session.as_str());
    app.request(
        "/link/start",
        link,
        json!({"org_id":Uuid::now_v7(),"device_name":"other","port":24862,
        "code_challenge":crypto::token().unwrap()}),
        403,
    )
    .await;
    app.attempt(link, "plan", "other@example.test", 403).await;
    assert_eq!(app.attempt(link, "plan", email, 200).await["linked"], true);
    app.attempt(link, "another", email, 409).await;
    app.attempt(None, "another", email, 401).await;
    let login = app.attempt(None, "plan", "changed@example.test", 200).await;
    assert!(login["token"].is_string());
    assert_eq!(login["org_id"], seed["org_id"]);
    let finance = "finance1@example.test";
    let treasurer = app.session(&pool, finance, true).await;
    app.attempt(Some(&treasurer), "finance", finance, 200).await;
    let challenge = app.attempt(None, "finance", finance, 200).await;
    assert_eq!(challenge["totp_required"], true);
    assert!(challenge.get("token").is_none());
    let officer = "president@example.test";
    let president = app.session(&pool, officer, true).await;
    app.attempt(Some(&president), "officer", officer, 403).await;
    sqlx::query("UPDATE sessions SET created_at=now()-interval '6 minutes' WHERE token_hash=$1")
        .bind(crypto::fingerprint(&session))
        .execute(&pool)
        .await?;
    app.attempt(link, "plan", email, 403).await;
    sqlx::query("UPDATE users SET locked_until=now()+interval '1 minute' WHERE email=$1")
        .bind(email)
        .execute(&pool)
        .await?;
    app.attempt(None, "plan", email, 401).await;
    sqlx::query("UPDATE users SET locked_until=NULL,disabled_at=now() WHERE email=$1")
        .bind(email)
        .execute(&pool)
        .await?;
    app.attempt(None, "plan", email, 401).await;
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

//! Disposable walkthrough. Create the ordinary ten test accounts first. Only
//! their fresh credentials are used, with the real router and no network calls.
use super::{AuthResult, INTERNAL, PgPool, TotpKey, Value, json, seed_dev};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use totp_rs::TOTP;
use tower::ServiceExt;
use uuid::Uuid;

fn string(value: &Value) -> AuthResult<&str> {
    value.as_str().ok_or(INTERNAL)
}

async fn request(app: &Router, path: &str, token: &str, body: Value) -> AuthResult<Value> {
    let mut builder = Request::builder()
        .method(if body.is_null() { "GET" } else { "POST" })
        .uri(format!("/api/v1/{path}"))
        .header("content-type", "application/json");
    if !token.is_empty() {
        builder = builder.header("authorization", format!("Bearer {token}"));
        if !body.is_null() {
            builder = builder.header("idempotency-key", Uuid::now_v7().to_string());
        }
    }
    let req = builder
        .body(Body::from(body.to_string()))
        .map_err(|_| INTERNAL)?;
    let response = app.clone().oneshot(req).await.map_err(|_| INTERNAL)?;
    if !response.status().is_success() {
        return Err(INTERNAL);
    }
    let bytes = to_bytes(response.into_body(), 256 * 1024)
        .await
        .map_err(|_| INTERNAL)?;
    serde_json::from_slice(&bytes).map_err(|_| INTERNAL)
}

async fn login(app: &Router, seed: &Value, email: &str) -> AuthResult<String> {
    let user = seed["accounts"]
        .as_array()
        .and_then(|users| users.iter().find(|u| u["email"] == email))
        .ok_or(INTERNAL)?;
    let mut result = request(
        app,
        "auth/login",
        "",
        json!({
            "org_id":seed["org_id"], "email":email, "password":user["password"],
            "device_name":"지출 시험 자료 준비"
        }),
    )
    .await?;
    if result["totp_required"] == true {
        let code = TOTP::from_url(string(&user["otpauth_url"])?)
            .map_err(|_| INTERNAL)?
            .generate_current()
            .map_err(|_| INTERNAL)?;
        result = request(
            app,
            "auth/totp",
            "",
            json!({"challenge":result["challenge"],"code":code}),
        )
        .await?;
    }
    Ok(string(&result["token"])?.to_owned())
}

async fn approve(app: &Router, document: &Value, reviewers: [&str; 2]) -> AuthResult<()> {
    let path = format!("documents/{}/approve", string(&document["id"])?);
    for reviewer in reviewers {
        request(app, &path, reviewer, json!({"target":document["target"]})).await?;
    }
    Ok(())
}

async fn prepare(
    app: &Router,
    term: &str,
    day: &str,
    lead: &str,
    reviewers: [&str; 2],
) -> AuthResult<Value> {
    let expenses = format!("expenses?term_id={term}");
    let before = request(app, &expenses, lead, Value::Null).await?;
    let dept = &before["department_id"];
    let budgets = request(app, &format!("budgets?term_id={term}"), lead, Value::Null).await?;
    let budget = request(
        app,
        &format!("budgets/changes?term_id={term}"),
        lead,
        json!({
            "semester":budgets["semester"],"revision":0,"reason":"체육대회 시험 예산",
            "lines":[{"department_id":dept,"name":"행사 준비물","amount":"150000"}]
        }),
    )
    .await?;
    approve(app, &budget, reviewers).await?;
    let data = request(app, &expenses, lead, Value::Null).await?;
    let item = |title: &str, name: &str, quantity: u32| {
        json!({
            "department_id":dept,"title":title,"planned_on":day,"purpose":"체육대회 진행",
            "budget_line_id":data["lines"][0]["id"],"payment":"card","disclosure":"해당 없음",
            "items":[{"name":name,"unit_price":"1000","quantity":quantity,"vendor":"TESTMART"}],
            "total":(quantity * 1000).to_string()
        })
    };
    let approved = request(app, &expenses, lead, item("촬영 연습용 생수", "생수", 60)).await?;
    approve(app, &approved, reviewers).await?;
    // No votes are cast for the second request. Both reviewers must act in the app.
    let pending = request(
        app,
        &expenses,
        lead,
        item("공동 결재용 수건", "응원 수건", 70),
    )
    .await?;
    Ok(json!({"day":day, "approved":approved["expense_id"], "pending":pending["expense_id"]}))
}

pub async fn seed_expenses_dev(pool: &PgPool, key: TotpKey) -> AuthResult<Value> {
    let mut seed = seed_dev(pool, &key).await?;
    let app = crate::router_with_key(Some(pool.clone()), Some(key));
    let day: String =
        sqlx::query_scalar("SELECT to_char(now() AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD')")
            .fetch_one(pool)
            .await?;
    let term = string(&seed["term_id"])?;
    let mut tokens = Vec::new();
    let prepared = async {
        for name in [
            "planning1@example.test",
            "president@example.test",
            "vice@example.test",
        ] {
            tokens.push(login(&app, &seed, name).await?);
        }
        prepare(&app, term, &day, &tokens[0], [&tokens[1], &tokens[2]]).await
    }
    .await;
    let mut closed = true;
    for token in tokens {
        closed &= request(&app, "auth/logout", &token, json!({}))
            .await
            .is_ok();
    }
    if !closed {
        return Err(INTERNAL);
    }
    seed["samples"]["expenses"] = prepared?;
    Ok(seed)
}

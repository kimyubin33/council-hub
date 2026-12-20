use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use core_types::{ErrorCode, ErrorResponse, Money};
use serde_json::{Value, json};
use server::{HttpError, router};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn decode(response: Response) -> Result<Value> {
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let bytes = to_bytes(response.into_body(), 4096).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[tokio::test]
async fn health_works_without_a_database_and_issues_new_request_ids() -> Result {
    let app = router(None);
    let mut ids = Vec::new();
    for _ in 0..2 {
        let request = Request::get("/api/v1/health")
            .header("x-request-id", "client-supplied")
            .body(Body::empty())?;
        let response = app.clone().oneshot(request).await?;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let id = Uuid::parse_str(response.headers()["x-request-id"].to_str()?)?;
        assert_eq!(id.get_version_num(), 7);
        ids.push(id);
        assert_eq!(decode(response).await?, json!({"status":"ok"}));
    }
    assert_ne!(ids[0], ids[1]);
    Ok(())
}

#[tokio::test]
async fn missing_database_unknown_route_and_wrong_method_use_shared_errors() -> Result {
    for (request, status, code) in [
        (
            Request::get("/api/v1/ready"),
            StatusCode::SERVICE_UNAVAILABLE,
            "SERVICE_UNAVAILABLE",
        ),
        (
            Request::get("/api/v1/unknown?token=sensitive"),
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
        ),
        (
            Request::post("/api/v1/health"),
            StatusCode::METHOD_NOT_ALLOWED,
            "METHOD_NOT_ALLOWED",
        ),
    ] {
        let response = router(None).oneshot(request.body(Body::empty())?).await?;
        assert_eq!(response.status(), status);
        assert!(response.headers().contains_key("x-request-id"));
        if status == StatusCode::METHOD_NOT_ALLOWED {
            assert!(response.headers()[header::ALLOW].to_str()?.contains("GET"));
        }
        let json = decode(response).await?;
        assert_eq!(json["error"]["code"], code);
        let error: ErrorResponse = serde_json::from_value(json)?;
        assert_eq!(error.error.message, error.error.code.message());
    }
    Ok(())
}

#[tokio::test]
async fn database_failures_are_redacted_and_do_not_break_liveness() -> Result {
    let pool = PgPoolOptions::new().connect_lazy("postgres://example:private@127.0.0.1/test")?;
    pool.close().await;
    let app = router(Some(pool));
    let ready = app
        .clone()
        .oneshot(Request::get("/api/v1/ready").body(Body::empty())?)
        .await?;
    assert_eq!(ready.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        decode(ready).await?,
        serde_json::to_value(ErrorResponse::from(ErrorCode::ServiceUnavailable))?
    );
    let live = app
        .oneshot(Request::get("/api/v1/health").body(Body::empty())?)
        .await?;
    assert_eq!(live.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn authentication_is_disabled_without_a_configured_key() -> Result {
    let pool = PgPoolOptions::new().connect_lazy("postgresql://localhost/test")?;
    let response = router(Some(pool))
        .oneshot(Request::post("/api/v1/auth/login").body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        decode(response).await?["error"]["code"],
        "SERVICE_UNAVAILABLE"
    );
    Ok(())
}

#[tokio::test]
async fn financial_error_matches_the_shared_contract() -> Result {
    let code = ErrorCode::BudgetExceeded {
        remaining: Money::new(120_000)?,
        requested: Money::new(350_000)?,
    };
    let response = HttpError(code).into_response();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        decode(response).await?,
        json!({"error": {
            "code": "BUDGET_EXCEEDED", "message": "예산 잔액을 넘습니다.",
            "detail": {"remaining": 120000, "requested": 350000}
        }})
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL with the project's migrations applied"]
async fn ready_when_the_database_matches_the_executable() -> Result {
    let pool = PgPoolOptions::new()
        .connect(&std::env::var("TEST_DATABASE_URL")?)
        .await?;
    let response = router(Some(pool.clone()))
        .oneshot(Request::get("/api/v1/ready").body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(decode(response).await?, json!({"status":"ready"}));
    pool.close().await;
    Ok(())
}

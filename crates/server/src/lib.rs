//! Council Hub HTTP API.

mod auth;
pub mod cloud;
mod error;
mod request_log;
pub mod storage;

pub use auth::sweep_minutes;
pub use auth::{Google, issue_officer, officer_trial, push};
pub use auth::{
    TotpKey, bootstrap_dev, seed_dev, seed_expenses_dev, seed_settings_dev, sweep_notifications,
};
pub use error::HttpError;

use std::time::Duration;

use axum::{Json, Router, extract::State, middleware, routing::get};
use core_types::ErrorCode;
use serde_json::{Value, json};
use sqlx::PgPool;

pub fn router(pool: Option<PgPool>) -> Router {
    router_with_key(pool, None)
}

pub fn router_with_key(pool: Option<PgPool>, key: Option<TotpKey>) -> Router {
    router_with_files(pool, key, storage::FileStore::memory())
}

pub fn router_with_files(
    pool: Option<PgPool>,
    key: Option<TotpKey>,
    files: storage::FileStore,
) -> Router {
    router_with_ai(pool, key, files, cloud::Cloud::default())
}

pub fn router_with_ai(
    pool: Option<PgPool>,
    key: Option<TotpKey>,
    files: storage::FileStore,
    cloud: cloud::Cloud,
) -> Router {
    Router::new()
        .merge(auth::routes(pool.clone(), key))
        .route("/api/v1/health", get(health))
        .route("/api/v1/ready", get(ready))
        .fallback(|| async { HttpError(ErrorCode::NotFound) })
        .method_not_allowed_fallback(|| async { HttpError(ErrorCode::MethodNotAllowed) })
        .layer(middleware::from_fn(request_log::record))
        .layer(axum::Extension(files))
        .layer(axum::Extension(cloud))
        .with_state(pool)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn ready(State(pool): State<Option<PgPool>>) -> Result<Json<Value>, HttpError> {
    let pool = pool.ok_or(HttpError(ErrorCode::ServiceUnavailable))?;
    // Bound both pool acquisition and the query, including a hung database.
    let result = tokio::time::timeout(Duration::from_secs(2), db::migrations_match(&pool)).await;
    match result {
        Ok(Ok(true)) => Ok(Json(json!({ "status": "ready" }))),
        _ => Err(HttpError(ErrorCode::ServiceUnavailable)),
    }
}

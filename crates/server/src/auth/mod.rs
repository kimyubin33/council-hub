//! Authentication boundaries. Never serialize SQL errors or submitted credentials.
mod crypto;
mod development;
mod google;
mod invites;
mod login;
mod officers;
mod sessions;
mod workspace;

pub use crypto::TotpKey;
pub use development::{seed_dev, seed_expenses_dev, seed_settings_dev};
pub use google::Google;
pub use invites::bootstrap_dev;
pub use officers::{issue_officer, officer_trial};
pub use workspace::approval::sweep_notifications;
pub use workspace::meeting::sweep_minutes;
pub use workspace::push;

use crate::HttpError;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request},
    http::request::Parts,
    routing::{delete, get, post},
};
use core_types::ErrorCode;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use std::sync::Arc;
use uuid::Uuid;

type AuthResult<T = Json<Value>> = Result<T, HttpError>;
const INVALID: HttpError = HttpError(ErrorCode::InvalidInput);
const DENIED: HttpError = HttpError(ErrorCode::Forbidden);
const CONFLICT: HttpError = HttpError(ErrorCode::Conflict);
const UNAUTHORIZED: HttpError = HttpError(ErrorCode::Unauthorized);
const FAILED: HttpError = HttpError(ErrorCode::AuthenticationFailed);
const UNAVAILABLE: HttpError = HttpError(ErrorCode::ServiceUnavailable);
const INTERNAL: HttpError = HttpError(ErrorCode::Internal);

#[derive(Clone)]
struct Auth {
    pool: PgPool,
    key: Arc<TotpKey>,
}

pub(super) fn routes(pool: Option<PgPool>, key: Option<TotpKey>) -> Router<Option<PgPool>> {
    let auth = pool.zip(key).map(|(pool, key)| Auth {
        pool,
        key: Arc::new(key),
    });
    Router::new()
        .merge(workspace::routes())
        .route("/api/v1/invites", post(invites::create).get(invites::list))
        .route("/api/v1/invites/{id}/approve", post(invites::approve))
        .route("/api/v1/invites/{id}/totp", post(invites::enroll))
        .route("/api/v1/invites/{id}/accept", post(invites::accept))
        .route("/api/v1/auth/login", post(login::password))
        .route("/api/v1/auth/google", get(google::availability))
        .route("/api/v1/auth/google/start", post(google::start))
        .route("/api/v1/auth/google/verify", post(google::verify))
        .route("/api/v1/auth/google/link/start", post(google::link_start))
        .route("/api/v1/auth/google/link/verify", post(google::link_verify))
        .route("/api/v1/enrollment/officer-code", post(officers::consume))
        .route("/api/v1/enrollment/totp/start", post(officers::start))
        .route("/api/v1/enrollment/totp/confirm", post(officers::confirm))
        .route("/api/v1/auth/totp", post(login::second_factor))
        .route("/api/v1/auth/security", post(login::security::change))
        .route("/api/v1/auth/logout", post(sessions::logout))
        .route(
            "/api/v1/sessions",
            get(sessions::list).delete(sessions::revoke),
        )
        .route("/api/v1/sessions/{id}", delete(sessions::revoke_path))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(auth)
}

impl FromRequestParts<Option<Auth>> for Auth {
    type Rejection = HttpError;
    async fn from_request_parts(_: &mut Parts, state: &Option<Auth>) -> AuthResult<Self> {
        state.clone().ok_or(UNAVAILABLE)
    }
}

// Never relay a JSON decoder's message: it can include a submitted value.
struct Input<T>(T);
impl<T: DeserializeOwned + Send> FromRequest<Option<Auth>> for Input<T> {
    type Rejection = HttpError;
    async fn from_request(req: Request, state: &Option<Auth>) -> AuthResult<Self> {
        Json::<T>::from_request(req, state)
            .await
            .map(|Json(input)| Self(input))
            .map_err(|_| INVALID)
    }
}

fn nonempty(value: &str, max_chars: usize) -> AuthResult<&str> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(INVALID);
    }
    Ok(value)
}

async fn audit(
    db: &mut PgConnection,
    org: Uuid,
    actor: Option<Uuid>,
    action: &str,
    kind: &str,
    target: Uuid,
) -> AuthResult<()> {
    sqlx::query(
        "INSERT INTO audit_log(org_id,created_by,action,target_type,target_id)
                 VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(org)
    .bind(actor)
    .bind(action)
    .bind(kind)
    .bind(target)
    .execute(db)
    .await?;
    Ok(())
}

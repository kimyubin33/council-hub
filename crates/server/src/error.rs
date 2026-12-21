use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use core_types::{ErrorCode, ErrorResponse};

/// Keep HTTP status codes out of the shared Rust/Wasm domain model.
#[derive(Copy, Clone, Debug)]
pub struct HttpError(pub ErrorCode);

impl From<sqlx::Error> for HttpError {
    fn from(error: sqlx::Error) -> Self {
        use sqlx::error::ErrorKind;
        let code = match error {
            sqlx::Error::Database(ref db) => match db.kind() {
                ErrorKind::UniqueViolation => ErrorCode::Conflict,
                ErrorKind::ForeignKeyViolation | ErrorKind::CheckViolation => {
                    ErrorCode::InvalidInput
                }
                _ => ErrorCode::Internal,
            },
            sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => {
                ErrorCode::ServiceUnavailable
            }
            _ => ErrorCode::Internal,
        };
        Self(code)
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let status = match self.0 {
            ErrorCode::InvalidInput | ErrorCode::InvalidId => StatusCode::BAD_REQUEST,
            ErrorCode::Unauthorized | ErrorCode::AuthenticationFailed => StatusCode::UNAUTHORIZED,
            ErrorCode::Forbidden => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::Conflict => StatusCode::CONFLICT,
            ErrorCode::AiDisabled => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::AiAmountUnverified | ErrorCode::AiNoEvidence | ErrorCode::AiInvalidDraft => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            ErrorCode::AiMonthlyLimit | ErrorCode::AiPersonalLimit => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::InvalidAmount
            | ErrorCode::AmountOverflow
            | ErrorCode::BudgetExceeded { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        };
        let mut response = (status, Json(ErrorResponse::from(self.0))).into_response();
        if matches!(self.0, ErrorCode::Unauthorized) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

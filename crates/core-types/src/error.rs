use crate::{Money, MoneyError};
use serde::{Deserialize, Serialize};

/// The machine-readable part of an API error. A detail belongs to its code,
/// so a missing or negative budget amount is rejected when decoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", content = "detail", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidInput,
    InvalidId,
    InvalidAmount,
    AmountOverflow,
    BudgetExceeded { remaining: Money, requested: Money },
    Unauthorized,
    AuthenticationFailed,
    Forbidden,
    NotFound,
    MethodNotAllowed,
    Conflict,
    AiDisabled,
    AiMonthlyLimit,
    AiPersonalLimit,
    AiAmountUnverified,
    AiNoEvidence,
    AiInvalidDraft,
    Internal,
    ServiceUnavailable,
}

impl ErrorCode {
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidInput => "입력 내용을 확인하세요.",
            Self::InvalidId => "식별자가 올바르지 않습니다.",
            Self::InvalidAmount => "금액을 0원 이상의 정수로 입력하세요.",
            Self::AmountOverflow => "금액이 저장 가능한 범위를 넘습니다.",
            Self::BudgetExceeded { .. } => "예산 잔액을 넘습니다.",
            Self::Unauthorized => "다시 로그인하세요.",
            Self::AuthenticationFailed => {
                "인증할 수 없습니다. 입력 정보를 확인하거나 잠시 후 다시 시도하세요."
            }
            Self::Forbidden => "이 작업에 필요한 권한이 없습니다.",
            Self::NotFound => "요청한 항목을 찾을 수 없습니다.",
            Self::MethodNotAllowed => "이 주소에서 지원하지 않는 요청 방식입니다.",
            Self::Conflict => "다른 작업으로 상태가 변경됐습니다. 새로 고침하세요.",
            Self::AiDisabled => "선택한 클라우드 AI를 사용할 수 없습니다.",
            Self::AiMonthlyLimit => "학생회 월간 AI 한도가 부족합니다.",
            Self::AiPersonalLimit => "개인 월간 AI 한도가 부족합니다.",
            Self::AiAmountUnverified => "금액 확인에 실패해 답변을 표시하지 않았습니다.",
            Self::AiNoEvidence => {
                "근거 조항을 확인할 수 없습니다. 조항 번호나 핵심어를 넣어 다시 질문하세요."
            }
            Self::AiInvalidDraft => "AI 초안의 근거와 형식을 확인할 수 없어 표시하지 않았습니다.",
            Self::Internal => "요청을 처리하지 못했습니다. 잠시 후 다시 시도하세요.",
            Self::ServiceUnavailable => "서비스를 이용할 수 없습니다. 잠시 후 다시 시도하세요.",
        }
    }
}

impl From<MoneyError> for ErrorCode {
    fn from(err: MoneyError) -> Self {
        match err {
            MoneyError::Overflow => Self::AmountOverflow,
            MoneyError::Negative | MoneyError::InvalidFormat => Self::InvalidAmount,
        }
    }
}

impl From<crate::InvalidId> for ErrorCode {
    fn from(_: crate::InvalidId) -> Self {
        Self::InvalidId
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: ApiError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    #[serde(flatten)]
    pub code: ErrorCode,
    pub message: String,
}

impl From<ErrorCode> for ErrorResponse {
    fn from(code: ErrorCode) -> Self {
        Self {
            error: ApiError {
                code,
                message: code.message().to_owned(),
            },
        }
    }
}

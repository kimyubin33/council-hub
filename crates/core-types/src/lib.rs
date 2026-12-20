//! Data contracts shared by the native server and the WebAssembly client.

mod access;
mod error;
pub mod ids;
mod money;
pub mod notifier;
pub mod rules;
pub mod workspace;

pub use access::{Member, RoomAccess, RoomKind};
pub use error::{ApiError, ErrorCode, ErrorResponse};
pub use ids::*;
pub use money::{Money, MoneyError};

use serde::{Deserialize, Serialize};

/// A role belongs to a membership in a particular term, not a login account.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Role {
    President,
    VicePresident,
    Treasurer,
    DeptLead,
    Auditor,
    Admin,
}

impl Role {
    pub const fn requires_totp(self) -> bool {
        matches!(
            self,
            Self::President | Self::VicePresident | Self::Treasurer
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::President => "학회장",
            Self::VicePresident => "부학회장",
            Self::Treasurer => "총무부장",
            Self::DeptLead => "부장",
            Self::Auditor => "감사",
            Self::Admin => "시스템 관리자",
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    Document,
    Ledger,
    Minutes,
    Report,
}

// PLAN §20.3 names the states. Transition rules stay in the domain crates.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocumentStatus {
    Draft,
    InReview,
    Approved,
    Rejected,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalDecision {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApproverKind {
    President,
    VicePresident,
    DeptLead,
    Delegate,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpenseStatus {
    Requested,
    Approved,
    Settling,
    Settled,
    Cancelled,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReceiptStatus {
    Captured,
    OriginalConfirmed,
    Mismatch,
    Lost,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaymentMethod {
    Card,
    Transfer,
    Reimbursement,
    Advance,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeriodStatus {
    Open,
    Closed,
}

//! Distinct identifiers prevent using, for example, a user as a department.
//!
//! ```compile_fail
//! use core_types::{DepartmentId, UserId};
//! fn assign(department: DepartmentId) {}
//! fn wrong(user: UserId) { assign(user); }
//! ```

use core::{fmt, str::FromStr};
use serde::{Deserialize, Serialize};
use uuid::{Uuid, Variant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidId;

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UUID v7 형식의 식별자가 필요합니다.")
    }
}

impl std::error::Error for InvalidId {}

macro_rules! ids {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "Uuid", into = "Uuid")]
        pub struct $name(Uuid);

        impl $name {
            #[cfg(not(target_family = "wasm"))]
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }
        }

        impl TryFrom<Uuid> for $name {
            type Error = InvalidId;

            fn try_from(id: Uuid) -> Result<Self, InvalidId> {
                if id.get_version_num() != 7 || id.get_variant() != Variant::RFC4122 {
                    return Err(InvalidId);
                }
                Ok(Self(id))
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl FromStr for $name {
            type Err = InvalidId;

            fn from_str(value: &str) -> Result<Self, InvalidId> {
                Uuid::parse_str(value).map_err(|_| InvalidId)?.try_into()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

ids!(
    OrgId,
    TermId,
    UserId,
    MembershipId,
    DepartmentId,
    SessionId,
    InviteId,
    JoinRequestId,
    RoomId,
    MessageId,
    FileId,
    FileVersionId,
    RecordId,
    DocumentId,
    NotificationId,
    AiRequestId,
    DocumentVersionId,
    ApprovalStepId,
    DelegationId,
    BudgetId,
    BudgetLineId,
    ExpenseId,
    ReceiptId,
    JournalEntryId,
    StatementId,
    JournalLineId,
    AccountId,
    SettlementId,
    AuditLogId,
    MeetingId,
    VoteId,
    TaskId,
    EventId,
);

//! PLAN 5.6–5.7. Pure validations shared by the server and Wasm.
//! The server resolves document links, membership, immutable files and Seoul
//! calendar dates. It must reload all of them in the transaction that posts.
mod archive;
pub mod bank;
mod chain;
mod evidence;
pub mod expense;
mod journal;
mod ledger;
pub mod opening;
mod settlement;

pub use archive::{ArchiveItem, Binder, Inspection, InventoryRow, Manifest};
pub use chain::{ChainError, ChainIssue, JournalLine, JournalRecord, Seal, verify_chain};
pub use evidence::{Details, LossReport, Original, Receipt, Upload};
pub use journal::{BudgetLine, Entry, Line, balance_at};
pub use ledger::{AccountKind, Ledger, Posting, Totals, Transaction};
pub use settlement::{ApprovalRef, ClosingChecks, ClosingSummary, Resolution, Settlement};

use time::Date;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidEntry,
    InvalidAccount,
    InvalidBudget,
    InvalidReversal,
    Encoding,
    ClosedPeriod,
    Overflow,
    Duplicate,
    OverBudget,
    NotReserved,
    ExtraApprovalRequired,
    InvalidDetails,
    Retake,
    Unverified,
    PaperRequired,
    WrongNumber,
    MissingLocation,
    MissingOriginal,
    AlreadyReviewed,
    ReasonRequired,
    Mismatch,
    Forbidden,
    Unapproved,
    WrongExpense,
    AmountMismatch,
    ClosingBlocked,
    IncompleteArchive,
    InvalidSample,
}

/// Also usable for dashboard warnings before a file has been uploaded.
pub fn capture_overdue(spent_on: Date, today: Date) -> bool {
    (today - spent_on).whole_days() > 3
}

/// Rules §24. The fourteenth calendar day is still on time.
pub fn advance_overdue(advanced_on: Date, today: Date) -> bool {
    (today - advanced_on).whole_days() > 14
}

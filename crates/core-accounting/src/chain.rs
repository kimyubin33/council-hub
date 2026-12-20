//! PLAN 20.4. The entry date is a Seoul calendar date. Creation time is
//! signed UTC epoch microseconds, matching PostgreSQL timestamptz precision.
use crate::{Error, Line, journal::validate_lines};
use core_types::{
    AccountId, BudgetLineId, ExpenseId, JournalEntryId, JournalLineId, Money, OrgId, UserId,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use time::Date;

pub(crate) const GENESIS: [u8; 32] = [0; 32];

/// Field order is part of the compact UTF-8 JSON format. Keep keys alphabetical.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JournalLine {
    pub account_id: AccountId,
    pub budget_line_id: Option<BudgetLineId>,
    pub credit: Money,
    pub debit: Money,
    pub entry_id: JournalEntryId,
    pub id: JournalLineId,
}

impl JournalLine {
    pub(crate) fn line(&self) -> Line {
        Line {
            account: self.account_id,
            debit: self.debit,
            credit: self.credit,
        }
    }

    pub(crate) fn net(&self) -> i128 {
        i128::from(self.debit.won()) - i128::from(self.credit.won())
    }
}

/// A snapshot can also be assembled from persisted rows for independent verification.
/// Only Ledger can commit to its own sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalRecord {
    pub id: JournalEntryId,
    pub org_id: OrgId,
    pub seq: i64,
    pub entry_date: Date,
    pub description: String,
    pub expense_id: Option<ExpenseId>,
    pub reverses_entry_id: Option<JournalEntryId>,
    pub created_by: UserId,
    pub created_at_micros: i64,
    pub lines: Vec<JournalLine>,
    pub prev_hash: [u8; 32],
    pub hash: [u8; 32],
}

impl JournalRecord {
    /// The previous digest is a binary prefix outside JSON. The current digest
    /// is only an output. Keep the remaining keys in lexicographic order.
    pub fn canonical_json(&self) -> Result<Vec<u8>, Error> {
        #[derive(Serialize)]
        struct Payload<'a> {
            created_at: i64,
            created_by: UserId,
            description: &'a str,
            entry_date: String,
            expense_id: Option<ExpenseId>,
            id: JournalEntryId,
            lines: Vec<&'a JournalLine>,
            org_id: OrgId,
            reverses_entry_id: Option<JournalEntryId>,
            seq: i64,
        }

        let mut lines: Vec<_> = self.lines.iter().collect();
        lines.sort_unstable_by_key(|line| line.id);
        serde_json::to_vec(&Payload {
            created_at: self.created_at_micros,
            created_by: self.created_by,
            description: &self.description,
            entry_date: self.entry_date.to_string(),
            expense_id: self.expense_id,
            id: self.id,
            lines,
            org_id: self.org_id,
            reverses_entry_id: self.reverses_entry_id,
            seq: self.seq,
        })
        .map_err(|_| Error::Encoding)
    }

    pub fn calculated_hash(&self) -> Result<[u8; 32], Error> {
        Ok(Sha256::new()
            .chain_update(self.prev_hash)
            .chain_update(self.canonical_json()?)
            .finalize()
            .into())
    }

    fn offsets(&self, original: &Self) -> bool {
        if original.reverses_entry_id.is_some()
            || self.entry_date < original.entry_date
            || self.expense_id != original.expense_id
            || self.lines.len() != original.lines.len()
        {
            return false;
        }
        // The correction has fresh line IDs. Compare multisets including the
        // budget account so duplicate, equal-amount splits still count.
        let mut expected: Vec<_> = original
            .lines
            .iter()
            .map(|l| (l.account_id, l.budget_line_id, l.credit, l.debit))
            .collect();
        let mut actual: Vec<_> = self
            .lines
            .iter()
            .map(|l| (l.account_id, l.budget_line_id, l.debit, l.credit))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        expected == actual
    }
}

/// Retain outside the live ledger at closing to detect a missing suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seal {
    pub org_id: OrgId,
    pub seq: i64,
    pub hash: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainIssue {
    Organization,
    Sequence,
    PreviousHash,
    Hash,
    InvalidEntry,
    Duplicate,
    Reversal,
    Seal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainError {
    /// First expected sequence that did not verify.
    pub seq: i64,
    pub issue: ChainIssue,
}

/// Read one organization's entries in sequence order. The optional seal may
/// describe an earlier prefix (e.g. the previous month), even after new postings.
pub fn verify_chain(
    org: OrgId,
    records: &[JournalRecord],
    seal: Option<Seal>,
) -> Result<Seal, ChainError> {
    let mut head = Seal {
        org_id: org,
        seq: 0,
        hash: GENESIS,
    };
    let mut entries = BTreeMap::new();
    let mut lines = BTreeSet::new();
    let mut reversals = BTreeSet::new();
    let mut expenses = BTreeSet::new();
    if seal.is_some_and(|s| s.org_id != org || s.seq < 0 || (s.seq == 0 && s.hash != GENESIS)) {
        return Err(ChainError {
            seq: 0,
            issue: ChainIssue::Seal,
        });
    }
    for record in records {
        let seq = head.seq + 1;
        let failure = |issue| ChainError { seq, issue };
        if record.org_id != org {
            return Err(failure(ChainIssue::Organization));
        }
        if record.seq != seq {
            return Err(failure(ChainIssue::Sequence));
        }
        if record.prev_hash != head.hash {
            return Err(failure(ChainIssue::PreviousHash));
        }
        if entries.contains_key(&record.id) || record.lines.iter().any(|l| !lines.insert(l.id)) {
            return Err(failure(ChainIssue::Duplicate));
        }
        if record.description.trim().is_empty()
            || record.lines.iter().any(|l| l.entry_id != record.id)
            || validate_lines(record.lines.iter().map(JournalLine::line)).is_err()
        {
            return Err(failure(ChainIssue::InvalidEntry));
        }
        if let Some(id) = record.reverses_entry_id {
            if !reversals.insert(id)
                || !entries
                    .get(&id)
                    .is_some_and(|&original| record.offsets(original))
            {
                return Err(failure(ChainIssue::Reversal));
            }
        } else if record.expense_id.is_some_and(|id| !expenses.insert(id)) {
            return Err(failure(ChainIssue::Duplicate));
        }
        if record.calculated_hash() != Ok(record.hash) {
            return Err(failure(ChainIssue::Hash));
        }
        head = Seal {
            org_id: org,
            seq,
            hash: record.hash,
        };
        if seal.is_some_and(|s| s.seq == seq && s.hash != head.hash) {
            return Err(failure(ChainIssue::Seal));
        }
        entries.insert(record.id, record);
    }
    if seal.is_some_and(|s| s.seq > head.seq) {
        return Err(ChainError {
            seq: head.seq + 1,
            issue: ChainIssue::Seal,
        });
    }
    Ok(head)
}

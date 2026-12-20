//! Organization-scoped append-only journal. The server supplies current
//! membership, approved links, locked budget data, IDs and local dates.
use crate::{
    BudgetLine, ChainError, Error, JournalLine, JournalRecord, Line, Resolution, Seal, Settlement,
    chain::GENESIS, journal::validate_lines, verify_chain,
};
use core_approval::{Delegations, Document, Review};
use core_types::{
    AccountId, BudgetLineId, DepartmentId, DocumentId, ExpenseId, JournalEntryId, JournalLineId,
    Member, Money, OrgId, TermId, UserId,
};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, Month};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum AccountKind {
    Asset,
    Liability,
    Income,
    Expense,
}

/// Server-generated IDs in the order of the debit rows, then credit rows.
/// Reversals follow the order of the original rows.
pub struct Posting<'a> {
    pub id: JournalEntryId,
    pub line_ids: Vec<JournalLineId>,
    pub date: Date,
    pub description: &'a str,
    pub actor: &'a Member,
    pub book: &'a Delegations,
}

/// Each expense uses one approved budget line, possibly split across cost accounts.
#[derive(Clone, Copy)]
pub enum Transaction<'a> {
    Income {
        source: AccountId,
        deposit: AccountId,
        amount: Money,
    },
    Expense {
        settlement: Settlement<'a>,
        document: &'a Document,
        costs: &'a [(AccountId, Money)],
        paid_from: AccountId,
        variance_reason: &'a str,
    },
    Reversal {
        original: JournalEntryId,
    },
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub income: i128,
    pub expenses: i128,
}

struct Budget {
    term: TermId,
    department: DepartmentId,
    line: BudgetLine,
}

struct Commitment {
    line: BudgetLineId,
    resolution: Resolution,
    excluded: BTreeSet<UserId>,
    variance_reason: Option<String>,
}

pub struct Ledger {
    org: OrgId,
    accounts: BTreeMap<AccountId, AccountKind>,
    budgets: BTreeMap<BudgetLineId, Budget>,
    commitments: BTreeMap<ExpenseId, Commitment>,
    used_approvals: BTreeSet<DocumentId>,
    closed: BTreeSet<(i32, Month)>,
    records: Vec<JournalRecord>,
    positions: BTreeMap<JournalEntryId, usize>,
    line_ids: BTreeSet<JournalLineId>,
    reversals: BTreeMap<JournalEntryId, JournalEntryId>,
}

impl Ledger {
    pub fn new(org: OrgId) -> Self {
        Self {
            org,
            accounts: BTreeMap::new(),
            budgets: BTreeMap::new(),
            commitments: BTreeMap::new(),
            used_approvals: BTreeSet::new(),
            closed: BTreeSet::new(),
            records: Vec::new(),
            positions: BTreeMap::new(),
            line_ids: BTreeSet::new(),
            reversals: BTreeMap::new(),
        }
    }

    /// Register the organization's trusted account catalog and finalized budget.
    pub fn register_account(&mut self, id: AccountId, kind: AccountKind) -> Result<(), Error> {
        if self.accounts.contains_key(&id) {
            return Err(Error::Duplicate);
        }
        self.accounts.insert(id, kind);
        Ok(())
    }

    pub fn register_budget(
        &mut self,
        id: BudgetLineId,
        term: TermId,
        department: DepartmentId,
        assigned: Money,
    ) -> Result<(), Error> {
        if self.budgets.contains_key(&id) {
            return Err(Error::Duplicate);
        }
        self.budgets.insert(
            id,
            Budget {
                term,
                department,
                line: BudgetLine::new(assigned),
            },
        );
        Ok(())
    }

    pub fn budget(&self, id: BudgetLineId) -> Option<&BudgetLine> {
        self.budgets.get(&id).map(|b| &b.line)
    }

    fn approval<'a>(
        &self,
        line: BudgetLineId,
        resolution: Resolution,
        doc: &'a Document,
    ) -> Result<&'a Review, Error> {
        let budget = self.budgets.get(&line).ok_or(Error::InvalidBudget)?;
        let review = resolution.approval.approved(doc, self.org, budget.term)?;
        if review.department_id != budget.department {
            return Err(Error::InvalidBudget);
        }
        if self.used_approvals.contains(&doc.id()) {
            return Err(Error::Duplicate);
        }
        Ok(review)
    }

    /// Recheck availability on final approval. A rejected reservation consumes no approval.
    pub fn reserve(
        &mut self,
        line: BudgetLineId,
        resolution: Resolution,
        doc: &Document,
        amount: Money,
    ) -> Result<(), Error> {
        if self.commitments.contains_key(&resolution.expense) {
            return Err(Error::Duplicate);
        }
        let review = self.approval(line, resolution, doc)?;
        let excluded = review
            .steps
            .iter()
            .filter_map(|step| step.reviewer)
            .collect();
        self.budgets
            .get_mut(&line)
            .ok_or(Error::InvalidBudget)?
            .line
            .reserve(resolution.expense, amount)?;
        self.used_approvals.insert(doc.id());
        self.commitments.insert(
            resolution.expense,
            Commitment {
                line,
                resolution,
                excluded,
                variance_reason: None,
            },
        );
        Ok(())
    }

    /// The approved amount here is the increment, never the replacement total.
    pub fn supplement(
        &mut self,
        resolution: Resolution,
        doc: &Document,
        extra: Money,
    ) -> Result<(), Error> {
        let id = resolution.expense;
        let line = self.commitments.get(&id).ok_or(Error::NotReserved)?.line;
        let review = self.approval(line, resolution, doc)?;
        let commitment = self.commitments.get_mut(&id).ok_or(Error::NotReserved)?;
        self.budgets
            .get_mut(&line)
            .ok_or(Error::InvalidBudget)?
            .line
            .increase(id, extra)?;
        commitment
            .excluded
            .extend(review.steps.iter().filter_map(|step| step.reviewer));
        self.used_approvals.insert(doc.id());
        Ok(())
    }

    pub fn variance_reason(&self, id: ExpenseId) -> Option<&str> {
        self.commitments.get(&id)?.variance_reason.as_deref()
    }

    /// Reflect an already approved close, including closed months loaded from storage.
    pub fn lock_month(&mut self, year: i32, month: Month) {
        self.closed.insert((year, month));
    }

    /// No mutable access to committed records or their lines.
    ///
    /// ```compile_fail
    /// use core_accounting::Ledger;
    /// fn erase(ledger: &mut Ledger) { ledger.records()[0].lines.clear(); }
    /// ```
    pub fn records(&self) -> &[JournalRecord] {
        &self.records
    }

    pub fn reversed_by(&self, original: JournalEntryId) -> Option<JournalEntryId> {
        self.reversals.get(&original).copied()
    }

    pub fn verify(&self, seal: Option<Seal>) -> Result<Seal, ChainError> {
        verify_chain(self.org, &self.records, seal)
    }

    fn through(&self, date: Date) -> impl Iterator<Item = &JournalLine> {
        self.records
            .iter()
            .filter(move |r| r.entry_date <= date)
            .flat_map(|r| &r.lines)
    }

    pub fn balance_at(&self, account: AccountId, date: Date) -> i128 {
        self.through(date)
            .filter(|l| l.account_id == account)
            .map(JournalLine::net)
            .sum()
    }

    pub fn totals_at(&self, date: Date) -> Totals {
        let mut totals = Totals::default();
        for row in self.through(date) {
            match self.accounts.get(&row.account_id) {
                Some(AccountKind::Income) => totals.income -= row.net(),
                Some(AccountKind::Expense) => totals.expenses += row.net(),
                _ => {}
            }
        }
        totals
    }

    /// All fallible checks, including ID uniqueness and hashing, precede the
    /// budget transition. Only infallible index updates follow that transition.
    pub fn post(
        &mut self,
        posting: Posting<'_>,
        transaction: Transaction<'_>,
    ) -> Result<&JournalRecord, Error> {
        let record = self.prepare(&posting, transaction)?;
        self.apply_budget(&record, transaction)?;
        if let Some(original) = record.reverses_entry_id {
            self.reversals.insert(original, record.id);
        }
        self.line_ids.extend(posting.line_ids);
        let position = self.records.len();
        self.positions.insert(record.id, position);
        self.records.push(record);
        Ok(&self.records[position])
    }

    fn prepare(&self, p: &Posting<'_>, tx: Transaction<'_>) -> Result<JournalRecord, Error> {
        if p.actor.org_id != self.org || !p.book.can_post_ledger(p.actor, false) {
            return Err(Error::Forbidden);
        }
        if self.closed.contains(&(p.date.year(), p.date.month())) {
            return Err(Error::ClosedPeriod);
        }
        if p.description.trim().is_empty() {
            return Err(Error::ReasonRequired);
        }
        let mut ids = BTreeSet::new();
        if self.positions.contains_key(&p.id)
            || p.line_ids
                .iter()
                .any(|id| self.line_ids.contains(id) || !ids.insert(*id))
        {
            return Err(Error::Duplicate);
        }
        let mut record = JournalRecord {
            id: p.id,
            org_id: self.org,
            seq: i64::try_from(self.records.len())
                .ok()
                .and_then(|n| n.checked_add(1))
                .ok_or(Error::Overflow)?,
            entry_date: p.date,
            description: p.description.trim().to_owned(),
            expense_id: None,
            reverses_entry_id: None,
            created_by: p.actor.user_id,
            created_at_micros: i64::try_from(p.book.now())
                .ok()
                .and_then(|seconds| seconds.checked_mul(1_000_000))
                .ok_or(Error::Overflow)?,
            lines: Vec::new(),
            prev_hash: self.records.last().map_or(GENESIS, |r| r.hash),
            hash: GENESIS,
        };
        let rows = match tx {
            Transaction::Income {
                source,
                deposit,
                amount,
            } => {
                if self.accounts.get(&source) != Some(&AccountKind::Income)
                    || self.accounts.get(&deposit) != Some(&AccountKind::Asset)
                {
                    return Err(Error::InvalidAccount);
                }
                vec![
                    (Line::debit(deposit, amount), None),
                    (Line::credit(source, amount), None),
                ]
            }
            Transaction::Expense {
                settlement,
                document,
                costs,
                paid_from,
                ..
            } => {
                let commitment = self
                    .commitments
                    .get(&settlement.expense)
                    .ok_or(Error::NotReserved)?;
                if commitment.excluded.contains(&p.actor.user_id) {
                    return Err(Error::Forbidden);
                }
                settlement.check_posting(p.book, p.actor, commitment.resolution, document)?;
                record.expense_id = Some(settlement.expense);
                self.expense_rows(costs, paid_from, settlement.actual, commitment.line)?
            }
            Transaction::Reversal { original } => {
                let index = self
                    .positions
                    .get(&original)
                    .ok_or(Error::InvalidReversal)?;
                let prior = &self.records[*index];
                if prior.reverses_entry_id.is_some()
                    || self.reversals.contains_key(&original)
                    || p.date < prior.entry_date
                {
                    return Err(Error::InvalidReversal);
                }
                if let Some(expense) = prior.expense_id {
                    let commitment = self.commitments.get(&expense).ok_or(Error::NotReserved)?;
                    if commitment.excluded.contains(&p.actor.user_id) {
                        return Err(Error::Forbidden);
                    }
                }
                record.expense_id = prior.expense_id;
                record.reverses_entry_id = Some(original);
                prior
                    .lines
                    .iter()
                    .map(|row| {
                        (
                            Line {
                                account: row.account_id,
                                debit: row.credit,
                                credit: row.debit,
                            },
                            row.budget_line_id,
                        )
                    })
                    .collect()
            }
        };
        if rows.len() != p.line_ids.len() {
            return Err(Error::InvalidEntry);
        }
        validate_lines(rows.iter().map(|(line, _)| *line))?;
        record.lines = rows
            .into_iter()
            .zip(&p.line_ids)
            .map(|((line, budget_line_id), id)| JournalLine {
                id: *id,
                entry_id: p.id,
                budget_line_id,
                account_id: line.account,
                debit: line.debit,
                credit: line.credit,
            })
            .collect();
        record.hash = record.calculated_hash()?;
        Ok(record)
    }

    fn expense_rows(
        &self,
        costs: &[(AccountId, Money)],
        paid_from: AccountId,
        actual: Money,
        budget: BudgetLineId,
    ) -> Result<Vec<(Line, Option<BudgetLineId>)>, Error> {
        if !matches!(
            self.accounts.get(&paid_from),
            Some(AccountKind::Asset | AccountKind::Liability)
        ) {
            return Err(Error::InvalidAccount);
        }
        let mut rows = Vec::with_capacity(costs.len() + 1);
        let mut total = Money::ZERO;
        for &(account, amount) in costs {
            if self.accounts.get(&account) != Some(&AccountKind::Expense) {
                return Err(Error::InvalidAccount);
            }
            total = total.checked_add(amount).map_err(|_| Error::Overflow)?;
            rows.push((Line::debit(account, amount), Some(budget)));
        }
        if total != actual {
            return Err(Error::AmountMismatch);
        }
        rows.push((Line::credit(paid_from, actual), None));
        Ok(rows)
    }

    fn apply_budget(&mut self, record: &JournalRecord, tx: Transaction<'_>) -> Result<(), Error> {
        let Some(id) = record.expense_id else {
            return Ok(());
        };
        let commitment = self.commitments.get_mut(&id).ok_or(Error::NotReserved)?;
        let line = &mut self
            .budgets
            .get_mut(&commitment.line)
            .ok_or(Error::InvalidBudget)?
            .line;
        match tx {
            Transaction::Expense {
                settlement,
                variance_reason,
                ..
            } => {
                line.settle(id, settlement.actual, variance_reason)?;
                if !variance_reason.trim().is_empty() {
                    commitment.variance_reason = Some(variance_reason.trim().to_owned());
                }
                for receipt in settlement.receipts {
                    commitment.excluded.insert(receipt.spender());
                    if let Some(approvers) = receipt.loss_approvers() {
                        commitment.excluded.extend(approvers);
                    }
                }
                Ok(())
            }
            Transaction::Reversal { .. } => line.reverse(id),
            Transaction::Income { .. } => Err(Error::InvalidEntry),
        }
    }
}

use crate::{Error, LossReport, Receipt};
use core_approval::{Delegations, Document, Matter, Review, ReviewTarget};
use core_types::{DocumentId, DocumentStatus, ExpenseId, Member, Money, OrgId, TermId};
use std::collections::BTreeSet;

/// Persisted link to a particular submitted version and approval round.
/// The server loads this from the expense or loss case, never from a vote request.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ApprovalRef {
    pub document: DocumentId,
    pub target: ReviewTarget,
}

impl ApprovalRef {
    pub(crate) fn approved(
        self,
        doc: &Document,
        org: OrgId,
        term: TermId,
    ) -> Result<&Review, Error> {
        if !doc.belongs_to(org, term)
            || doc.id() != self.document
            || doc.matter() != Matter::Ordinary
            || doc.status() != DocumentStatus::Approved
        {
            return Err(Error::Unapproved);
        }
        let review = &doc.versions().last().ok_or(Error::Unapproved)?.review;
        let [first, second] = &review.steps;
        if review.target != self.target
            || first.reviewer.is_none()
            || second.reviewer.is_none()
            || first.reviewer == second.reviewer
            || review.approved_by(doc.author())
        {
            return Err(Error::Unapproved);
        }
        Ok(review)
    }
}

/// The server supplies the approved version linked to this expense.
#[derive(Debug, Copy, Clone)]
pub struct Resolution {
    pub expense: ExpenseId,
    pub approval: ApprovalRef,
}

#[derive(Debug, Copy, Clone)]
pub struct Settlement<'a> {
    pub expense: ExpenseId,
    pub actual: Money,
    pub receipts: &'a [Receipt],
}

impl Settlement<'_> {
    pub fn check_evidence(&self) -> Result<(), Error> {
        if self.receipts.is_empty() {
            return Err(Error::MissingOriginal);
        }
        let mut total = Money::ZERO;
        let mut ids = BTreeSet::new();
        for r in self.receipts {
            if r.expense() != self.expense {
                return Err(Error::WrongExpense);
            }
            if !ids.insert(r.id()) {
                return Err(Error::Duplicate);
            }
            total = total
                .checked_add(r.verified_amount()?)
                .map_err(|_| Error::Overflow)?;
        }
        if total != self.actual {
            return Err(Error::AmountMismatch);
        }
        Ok(())
    }

    /// Authorization and evidence checks. Budget and period checks are separate.
    pub fn check_posting(
        &self,
        book: &Delegations,
        actor: &Member,
        resolution: Resolution,
        doc: &Document,
    ) -> Result<(), Error> {
        if resolution.expense != self.expense {
            return Err(Error::WrongExpense);
        }
        if book.check_member(actor).is_err() {
            return Err(Error::Forbidden);
        }
        let review = resolution
            .approval
            .approved(doc, actor.org_id, actor.term_id)?;
        if !book.can_post_ledger(actor, review.approved_by(actor.user_id)) {
            return Err(Error::Forbidden);
        }
        self.check_evidence()?;
        for r in self.receipts {
            if !r.belongs_to(actor)
                || r.spender() == actor.user_id
                || r.loss_approved_by(actor.user_id)
            {
                return Err(Error::Forbidden);
            }
            if r.loss()
                .is_some_and(|l| l.approval.document == resolution.approval.document)
            {
                return Err(Error::Unapproved);
            }
        }
        Ok(())
    }
}

/// Inputs to recheck at both the request and the final approval of a closing.
/// The caller must include every expense for the month, including empty sets.
#[derive(Debug, Clone, Copy)]
pub struct ClosingChecks {
    pub bank_difference: i128,
    pub unexplained_advances: usize,
    pub chain_valid: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClosingSummary {
    pub losses: Vec<LossReport>,
}

impl ClosingChecks {
    pub fn check(&self, expenses: &[Settlement<'_>]) -> Result<ClosingSummary, Error> {
        if self.bank_difference != 0 || self.unexplained_advances != 0 || !self.chain_valid {
            return Err(Error::ClosingBlocked);
        }
        let mut losses = Vec::new();
        let mut ids = BTreeSet::new();
        let mut receipt_ids = BTreeSet::new();
        let mut scope = None;
        for expense in expenses {
            if !ids.insert(expense.expense) {
                return Err(Error::Duplicate);
            }
            expense.check_evidence()?;
            for receipt in expense.receipts {
                if *scope.get_or_insert(receipt.scope()) != receipt.scope() {
                    return Err(Error::Forbidden);
                }
                if !receipt_ids.insert(receipt.id()) {
                    return Err(Error::Duplicate);
                }
            }
            losses.extend(expense.receipts.iter().filter_map(Receipt::loss));
        }
        Ok(ClosingSummary { losses })
    }
}

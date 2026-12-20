use crate::{ApprovalRef, Error};
use core_approval::{Delegations, Document};
use core_types::{
    ApproverKind, ExpenseId, FileVersionId, Member, Money, OrgId, ReceiptId, ReceiptStatus, Role,
    TermId, UserId,
};
use sha2::{Digest, Sha256};
use time::Date;

/// Server-supplied assessment of the original file. A preview is never evidence.
#[derive(Debug, Clone, Copy)]
pub enum Original {
    Photo { all_corners: bool, sharp: bool },
    Electronic,
}

#[derive(Debug, Clone, Copy)]
pub struct Upload {
    pub id: ReceiptId,
    pub expense: ExpenseId,
    pub file: FileVersionId,
    pub spender: UserId,
    pub serial: u32,
    pub captured_on: Date,
    pub kind: Original,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub spent_on: Date,
    pub vendor: String,
    pub amount: Money,
}

/// Server-resolved link between a particular receipt and its loss document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LossReport {
    pub receipt: ReceiptId,
    pub approval: ApprovalRef,
}

#[derive(Debug, Clone)]
enum Paper {
    Pending,
    Submitted,
    Confirmed {
        by: UserId,
        location: String,
        at: u64,
    },
    Mismatch {
        by: UserId,
        reason: String,
        at: u64,
    },
    Lost {
        report: LossReport,
        approvers: [UserId; 2],
    },
}

#[derive(Debug, Clone)]
pub struct Receipt {
    upload: Upload,
    org: OrgId,
    term: TermId,
    uploader: UserId,
    digest: [u8; 32],
    details: Option<Details>,
    paper: Paper,
}

impl Receipt {
    /// The original file version and its digest have no replacement operation.
    ///
    /// ```compile_fail
    /// use core_accounting::Receipt;
    /// fn replace(r: &mut Receipt) { r.digest = [0; 32]; }
    /// ```
    pub fn capture(upload: Upload, actor: &Member, bytes: &[u8]) -> Result<Self, Error> {
        if actor.archived || matches!(actor.role, Role::Admin | Role::Auditor) {
            return Err(Error::Forbidden);
        }
        if bytes.is_empty() {
            return Err(Error::MissingOriginal);
        }
        if upload.serial == 0 {
            return Err(Error::InvalidDetails);
        }
        if let Original::Photo { all_corners, sharp } = upload.kind
            && (!all_corners || !sharp)
        {
            return Err(Error::Retake);
        }
        Ok(Self {
            upload,
            org: actor.org_id,
            term: actor.term_id,
            uploader: actor.user_id,
            digest: Sha256::digest(bytes).into(),
            details: None,
            paper: Paper::Pending,
        })
    }

    pub fn id(&self) -> ReceiptId {
        self.upload.id
    }
    pub(crate) fn scope(&self) -> (OrgId, TermId) {
        (self.org, self.term)
    }
    pub(crate) fn sort_key(&self) -> (i32, u32) {
        (self.upload.captured_on.year(), self.upload.serial)
    }
    pub fn expense(&self) -> ExpenseId {
        self.upload.expense
    }
    pub fn file(&self) -> FileVersionId {
        self.upload.file
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn spender(&self) -> UserId {
        self.upload.spender
    }
    pub fn number(&self) -> String {
        format!(
            "{:04}-{:04}",
            self.upload.captured_on.year(),
            self.upload.serial
        )
    }
    pub(crate) fn belongs_to(&self, actor: &Member) -> bool {
        self.org == actor.org_id && self.term == actor.term_id
    }

    /// Only explicit human confirmation calls this method. OCR suggestions stay outside.
    pub fn verify_details(&mut self, mut details: Details) -> Result<(), Error> {
        if self.details.is_some() {
            return Err(Error::AlreadyReviewed);
        }
        details.vendor = details.vendor.trim().to_owned();
        if details.vendor.is_empty()
            || details.amount == Money::ZERO
            || details.spent_on > self.upload.captured_on
        {
            return Err(Error::InvalidDetails);
        }
        self.details = Some(details);
        Ok(())
    }

    pub fn details(&self) -> Result<&Details, Error> {
        self.details.as_ref().ok_or(Error::Unverified)
    }

    pub fn is_late(&self) -> Result<bool, Error> {
        Ok(crate::capture_overdue(
            self.details()?.spent_on,
            self.upload.captured_on,
        ))
    }

    pub fn duplicate_of(&self, other: &Self) -> bool {
        self.org == other.org
            && self.id() != other.id()
            && (self.digest == other.digest
                || (self.details.is_some() && self.details == other.details))
    }

    /// For electronic originals, this records delivery of the numbered printout.
    pub fn submit_paper(&mut self, written_number: &str) -> Result<(), Error> {
        self.details()?;
        if !matches!(self.paper, Paper::Pending) {
            return Err(Error::AlreadyReviewed);
        }
        if written_number.trim() != self.number() {
            return Err(Error::WrongNumber);
        }
        self.paper = Paper::Submitted;
        Ok(())
    }

    fn check_reviewer(&self, book: &Delegations, actor: &Member) -> Result<(), Error> {
        if book.check_member(actor).is_err()
            || !self.belongs_to(actor)
            || actor.role != Role::Treasurer
            || actor.user_id == self.uploader
            || actor.user_id == self.spender()
        {
            return Err(Error::Forbidden);
        }
        match self.paper {
            Paper::Submitted => Ok(()),
            Paper::Pending => Err(Error::PaperRequired),
            _ => Err(Error::AlreadyReviewed),
        }
    }

    pub fn confirm(
        &mut self,
        book: &Delegations,
        actor: &Member,
        location: &str,
    ) -> Result<(), Error> {
        self.check_reviewer(book, actor)?;
        if location.trim().is_empty() {
            return Err(Error::MissingLocation);
        }
        self.paper = Paper::Confirmed {
            by: actor.user_id,
            location: location.trim().to_owned(),
            at: book.now(),
        };
        Ok(())
    }

    pub fn mismatch(
        &mut self,
        book: &Delegations,
        actor: &Member,
        reason: &str,
    ) -> Result<(), Error> {
        self.check_reviewer(book, actor)?;
        if reason.trim().is_empty() {
            return Err(Error::ReasonRequired);
        }
        self.paper = Paper::Mismatch {
            by: actor.user_id,
            reason: reason.trim().to_owned(),
            at: book.now(),
        };
        Ok(())
    }

    pub fn accept_loss(&mut self, report: LossReport, doc: &Document) -> Result<(), Error> {
        self.details()?;
        if !matches!(self.paper, Paper::Pending | Paper::Submitted) {
            return Err(Error::AlreadyReviewed);
        }
        if report.receipt != self.id() {
            return Err(Error::Unapproved);
        }
        let review = report.approval.approved(doc, self.org, self.term)?;
        if review.steps.each_ref().map(|s| s.kind)
            != [ApproverKind::President, ApproverKind::VicePresident]
        {
            return Err(Error::Unapproved);
        }
        let [Some(a), Some(b)] = review.steps.each_ref().map(|s| s.reviewer) else {
            return Err(Error::Unapproved);
        };
        self.paper = Paper::Lost {
            report,
            approvers: [a, b],
        };
        Ok(())
    }

    pub fn status(&self) -> ReceiptStatus {
        match self.paper {
            Paper::Pending | Paper::Submitted => ReceiptStatus::Captured,
            Paper::Confirmed { .. } => ReceiptStatus::OriginalConfirmed,
            Paper::Mismatch { .. } => ReceiptStatus::Mismatch,
            Paper::Lost { .. } => ReceiptStatus::Lost,
        }
    }

    pub fn reviewer(&self) -> Option<UserId> {
        match self.paper {
            Paper::Confirmed { by, .. } | Paper::Mismatch { by, .. } => Some(by),
            _ => None,
        }
    }
    pub fn reviewed_at(&self) -> Option<u64> {
        match self.paper {
            Paper::Confirmed { at, .. } | Paper::Mismatch { at, .. } => Some(at),
            _ => None,
        }
    }
    pub fn location(&self) -> Option<&str> {
        if let Paper::Confirmed { location, .. } = &self.paper {
            Some(location)
        } else {
            None
        }
    }
    pub fn reason(&self) -> Option<&str> {
        if let Paper::Mismatch { reason, .. } = &self.paper {
            Some(reason)
        } else {
            None
        }
    }
    pub fn loss(&self) -> Option<LossReport> {
        if let Paper::Lost { report, .. } = self.paper {
            Some(report)
        } else {
            None
        }
    }
    pub(crate) fn loss_approved_by(&self, actor: UserId) -> bool {
        matches!(self.paper, Paper::Lost {approvers,..} if approvers.contains(&actor))
    }
    pub(crate) fn loss_approvers(&self) -> Option<[UserId; 2]> {
        match self.paper {
            Paper::Lost { approvers, .. } => Some(approvers),
            _ => None,
        }
    }

    pub(crate) fn verified_amount(&self) -> Result<Money, Error> {
        match self.paper {
            Paper::Confirmed { .. } | Paper::Lost { .. } => Ok(self.details()?.amount),
            Paper::Mismatch { .. } => Err(Error::Mismatch),
            _ => Err(Error::MissingOriginal),
        }
    }
}

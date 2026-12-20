//! Document approvals and time-limited delegation. No I/O, clock or ID generation.
//! Callers resolve current memberships, conflicts and scoped IDs on the server.
//! Persistence must serialize transitions for the same document.
mod delegation;
mod review;

pub use delegation::{
    Delegation, DelegationEvent, DelegationEventKind, DelegationMark, DelegationStatus,
    Delegations, EndReason, Matter, WaitStatus,
};
pub use review::{Decision, Review, ReviewTarget, Step};

use core_types::{
    ApproverKind, DelegationId, DepartmentId, DocumentId, DocumentStatus, DocumentVersionId,
    FileVersionId, Member, OrgId, Role, TermId, UserId,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ApprovalError {
    Forbidden,
    WrongState,
    StaleReview,
    AlreadyDecided,
    IncompleteDraft,
    VersionExists,
    ReasonTooShort,
    UnchangedDepartment,
    RoundOverflow,
    InactiveDelegation,
    InvalidRoster,
    TooEarly,
    ClockReversed,
    InvalidPeriod,
    DuplicateDelegation,
    OverlappingDelegation,
    DuplicateConsent,
    Suspended,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Draft {
    pub title: String,
    pub body: String,
    pub department_id: Option<DepartmentId>,
    pub files: Vec<FileVersionId>,
}

/// Read-only through Document::versions(). Content and author role are frozen
/// at submission. Correction rounds preserve who changed the assignment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub number: usize,
    pub author_role: Role,
    pub content: Draft,
    pub previous_reviews: Vec<Review>,
    pub review: Review,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    id: DocumentId,
    matter: Matter,
    org: OrgId,
    term: TermId,
    author: UserId,
    draft: Option<Draft>,
    versions: Vec<Version>,
}

impl Document {
    /// Rehydrate trusted, ordered rows. Never accept versions from a command body.
    pub fn restore(
        id: DocumentId,
        org: OrgId,
        term: TermId,
        author: UserId,
        matter: Matter,
        draft: Option<Draft>,
        versions: Vec<Version>,
    ) -> Result<Self, ApprovalError> {
        if (draft.is_none() && versions.is_empty())
            || versions.iter().enumerate().any(|(i, v)| {
                v.number != i + 1
                    || v.review.target.round as usize != v.previous_reviews.len() + 1
                    || ((i + 1 < versions.len() || draft.is_some())
                        && v.review.status() != DocumentStatus::Rejected)
            })
        {
            return Err(ApprovalError::WrongState);
        }
        Ok(Self {
            id,
            org,
            term,
            author,
            matter,
            draft,
            versions,
        })
    }

    pub fn new(id: DocumentId, author: &Member, draft: Draft) -> Result<Self, ApprovalError> {
        Self::for_matter(id, author, Matter::Ordinary, draft)
    }

    /// The document type is assigned by the server, separately from editable text.
    pub fn for_matter(
        id: DocumentId,
        author: &Member,
        matter: Matter,
        draft: Draft,
    ) -> Result<Self, ApprovalError> {
        let doc = Self {
            id,
            matter,
            org: author.org_id,
            term: author.term_id,
            author: author.user_id,
            draft: Some(draft),
            versions: Vec::new(),
        };
        doc.require_author(author)?;
        Ok(doc)
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }
    pub fn belongs_to(&self, org: OrgId, term: TermId) -> bool {
        self.org == org && self.term == term
    }
    pub fn matter(&self) -> Matter {
        self.matter
    }
    pub fn author(&self) -> UserId {
        self.author
    }
    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// Even a caller with exclusive access cannot edit a submitted version.
    ///
    /// ```compile_fail
    /// use core_approval::Document;
    /// fn overwrite(doc: &mut Document) {
    ///     doc.versions()[0].content.body.clear();
    /// }
    /// ```
    pub fn versions(&self) -> &[Version] {
        &self.versions
    }

    pub fn status(&self) -> DocumentStatus {
        match (self.draft.as_ref(), self.versions.last()) {
            (None, Some(version)) => version.review.status(),
            _ => DocumentStatus::Draft,
        }
    }

    fn require_active(&self, actor: &Member) -> Result<(), ApprovalError> {
        if !self.belongs_to(actor.org_id, actor.term_id) || actor.archived {
            return Err(ApprovalError::Forbidden);
        }
        Ok(())
    }

    fn require_author(&self, actor: &Member) -> Result<(), ApprovalError> {
        self.require_active(actor)?;
        let allowed = match self.matter {
            Matter::SettingsChange => actor.role == Role::Admin,
            _ => !matches!(actor.role, Role::Admin | Role::Auditor),
        };
        if actor.user_id != self.author || !allowed {
            return Err(ApprovalError::Forbidden);
        }
        Ok(())
    }

    pub fn edit(&mut self, author: &Member, content: Draft) -> Result<(), ApprovalError> {
        self.require_author(author)?;
        *self.draft.as_mut().ok_or(ApprovalError::WrongState)? = content;
        Ok(())
    }

    /// For a council-wide submission the caller supplies the finance department ID.
    pub fn submit(
        &mut self,
        book: &Delegations,
        author: &Member,
        version: DocumentVersionId,
    ) -> Result<ReviewTarget, ApprovalError> {
        self.require_author(author)?;
        book.check_scope(self.org, self.term)?;
        book.check_actor(author)?;
        book.require_allowed(self.matter)?;
        let draft = self.draft.as_ref().ok_or(ApprovalError::WrongState)?;
        if draft.title.trim().is_empty() || draft.body.trim().is_empty() {
            return Err(ApprovalError::IncompleteDraft);
        }
        let department = draft.department_id.ok_or(ApprovalError::IncompleteDraft)?;
        if matches!(author.role, Role::DeptLead | Role::Treasurer)
            && author.department_id != Some(department)
        {
            return Err(ApprovalError::Forbidden);
        }
        if self
            .versions
            .iter()
            .any(|v| v.review.target.version == version)
        {
            return Err(ApprovalError::VersionExists);
        }
        let target = ReviewTarget { version, round: 1 };
        let review = Review::new(target, author.role, department, None, book.now())?;
        let content = self.draft.take().ok_or(ApprovalError::WrongState)?;
        self.versions.push(Version {
            number: self.versions.len() + 1,
            author_role: author.role,
            content,
            review,
            previous_reviews: Vec::new(),
        });
        Ok(target)
    }

    fn current(
        &self,
        target: ReviewTarget,
        expected: DocumentStatus,
    ) -> Result<&Version, ApprovalError> {
        if self.draft.is_some() {
            return Err(ApprovalError::WrongState);
        }
        let version = self.versions.last().ok_or(ApprovalError::WrongState)?;
        if version.review.target != target {
            return Err(ApprovalError::StaleReview);
        }
        if version.review.status() != expected {
            return Err(ApprovalError::WrongState);
        }
        Ok(version)
    }

    /// The server supplies freshly checked conflict and membership facts for each action.
    pub fn pending_for(
        &self,
        book: &Delegations,
        reviewer: &Member,
        target: ReviewTarget,
        conflict: bool,
    ) -> Result<ApproverKind, ApprovalError> {
        self.require_active(reviewer)?;
        book.check_scope(self.org, self.term)?;
        book.check_actor(reviewer)?;
        book.require_allowed(self.matter)?;
        if book.active().is_some_and(|d| d.absent == reviewer.user_id) {
            return Err(ApprovalError::Forbidden);
        }
        let version = self.current(target, DocumentStatus::InReview)?;
        version
            .review
            .pending_for(reviewer, self.author, version.author_role, conflict)
    }

    pub fn decide(
        &mut self,
        book: &mut Delegations,
        reviewer: &Member,
        target: ReviewTarget,
        conflict: bool,
        action: Decision<'_>,
    ) -> Result<DocumentStatus, ApprovalError> {
        let kind = self.pending_for(book, reviewer, target, conflict)?;
        let version = self.versions.last_mut().ok_or(ApprovalError::WrongState)?;
        let status = version
            .review
            .record(kind, reviewer.user_id, action, None, book.now())?;
        book.review_changed(self);
        Ok(status)
    }

    /// The mandate authorizes one office. Do not change the treasurer's actual role.
    pub fn pending_as_delegate(
        &self,
        book: &Delegations,
        id: DelegationId,
        reviewer: &Member,
        target: ReviewTarget,
        conflict: bool,
    ) -> Result<ApproverKind, ApprovalError> {
        self.require_active(reviewer)?;
        book.check_scope(self.org, self.term)?;
        book.require_allowed(self.matter)?;
        let authority = book.authority(id, reviewer)?;
        if conflict || self.author == reviewer.user_id || self.author == authority.absent {
            return Err(ApprovalError::Forbidden);
        }
        let version = self.current(target, DocumentStatus::InReview)?;
        version.review.available(authority.office, reviewer.user_id)
    }

    pub fn decide_as_delegate(
        &mut self,
        book: &Delegations,
        id: DelegationId,
        reviewer: &Member,
        target: ReviewTarget,
        conflict: bool,
        action: Decision<'_>,
    ) -> Result<DocumentStatus, ApprovalError> {
        let kind = self.pending_as_delegate(book, id, reviewer, target, conflict)?;
        let absent = book.authority(id, reviewer)?.absent;
        let version = self.versions.last_mut().ok_or(ApprovalError::WrongState)?;
        version.review.record(
            kind,
            reviewer.user_id,
            action,
            Some(DelegationMark { id, absent }),
            book.now(),
        )
    }

    /// Only the other officer may correct an assignment, before making a decision.
    /// Supersede the complete round instead of transferring any signed step.
    pub fn correct_department(
        &mut self,
        book: &mut Delegations,
        reviewer: &Member,
        target: ReviewTarget,
        conflict: bool,
        department: DepartmentId,
    ) -> Result<ReviewTarget, ApprovalError> {
        let kind = self.pending_for(book, reviewer, target, conflict)?;
        let version = self.versions.last_mut().ok_or(ApprovalError::WrongState)?;
        if !matches!(version.author_role, Role::President | Role::VicePresident)
            || !matches!(kind, ApproverKind::President | ApproverKind::VicePresident)
        {
            return Err(ApprovalError::Forbidden);
        }
        if department == version.review.department_id {
            return Err(ApprovalError::UnchangedDepartment);
        }
        let next = ReviewTarget {
            version: target.version,
            round: target
                .round
                .checked_add(1)
                .ok_or(ApprovalError::RoundOverflow)?,
        };
        let review = Review::new(
            next,
            version.author_role,
            department,
            Some(reviewer.user_id),
            book.now(),
        )?;
        version
            .previous_reviews
            .push(std::mem::replace(&mut version.review, review));
        book.review_changed(self);
        Ok(next)
    }

    /// Begin a separate draft. All old text, attachment versions and decisions survive.
    pub fn revise(&mut self, author: &Member, target: ReviewTarget) -> Result<(), ApprovalError> {
        if self.matter == Matter::SettingsChange {
            return Err(ApprovalError::Forbidden);
        }
        self.require_author(author)?;
        let version = self.current(target, DocumentStatus::Rejected)?;
        let mut draft = version.content.clone();
        draft.department_id = Some(version.review.department_id);
        self.draft = Some(draft);
        Ok(())
    }
}

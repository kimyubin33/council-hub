use crate::{ApprovalError, DelegationMark};
use core_types::{
    ApprovalDecision, ApproverKind, DepartmentId, DocumentStatus, DocumentVersionId, Member, Role,
    UserId,
};

/// An action from the current reviewer. Pending is a stored state, never an action.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Decision<'a> {
    Approve,
    Reject(&'a str),
}

/// Match both fields, since correcting the department changes the reviewers
/// without changing the submitted text or attachment versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewTarget {
    pub version: DocumentVersionId,
    pub round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Step {
    pub kind: ApproverKind,
    pub delegation: Option<DelegationMark>,
    pub decision: ApprovalDecision,
    pub reviewer: Option<UserId>,
    pub decided_at: Option<u64>,
    pub reason: Option<String>,
}

impl Step {
    /// Preserve the original office even when a substitute made the decision.
    pub fn decided_as(&self) -> ApproverKind {
        if self.delegation.is_some() {
            ApproverKind::Delegate
        } else {
            self.kind
        }
    }

    fn pending(kind: ApproverKind) -> Self {
        Self {
            kind,
            delegation: None,
            decision: ApprovalDecision::Pending,
            reviewer: None,
            decided_at: None,
            reason: None,
        }
    }

    fn record(&mut self, reviewer: UserId, action: Decision<'_>) -> Result<(), ApprovalError> {
        let (decision, reason) = match action {
            Decision::Approve => (ApprovalDecision::Approved, None),
            Decision::Reject(text) => {
                let reason = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if reason.chars().count() < 10 {
                    return Err(ApprovalError::ReasonTooShort);
                }
                (ApprovalDecision::Rejected, Some(reason))
            }
        };
        self.decision = decision;
        self.reason = reason;
        self.reviewer = Some(reviewer);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Review {
    pub target: ReviewTarget,
    pub requested_at: u64,
    pub department_id: DepartmentId,
    pub corrected_by: Option<UserId>,
    pub steps: [Step; 2],
}

impl Review {
    pub(crate) fn new(
        target: ReviewTarget,
        author_role: Role,
        department_id: DepartmentId,
        corrected_by: Option<UserId>,
        requested_at: u64,
    ) -> Result<Self, ApprovalError> {
        use ApproverKind::{DeptLead, President, VicePresident};
        let kinds = match author_role {
            Role::President => [VicePresident, DeptLead],
            Role::VicePresident => [President, DeptLead],
            // Document::require_author limits administrators to settings requests.
            Role::DeptLead | Role::Treasurer | Role::Admin => [President, VicePresident],
            Role::Auditor => return Err(ApprovalError::Forbidden),
        };
        Ok(Self {
            target,
            requested_at,
            department_id,
            corrected_by,
            steps: kinds.map(Step::pending),
        })
    }

    pub fn status(&self) -> DocumentStatus {
        use ApprovalDecision::{Approved, Rejected};
        match self.steps.each_ref().map(|s| s.decision) {
            [Rejected, _] | [_, Rejected] => DocumentStatus::Rejected,
            [Approved, Approved] => DocumentStatus::Approved,
            _ => DocumentStatus::InReview,
        }
    }

    pub fn approved_by(&self, user: UserId) -> bool {
        self.steps
            .iter()
            .any(|s| s.reviewer == Some(user) && s.decision == ApprovalDecision::Approved)
    }

    pub(crate) fn pending_for(
        &self,
        reviewer: &Member,
        author: UserId,
        author_role: Role,
        conflict: bool,
    ) -> Result<ApproverKind, ApprovalError> {
        if !reviewer.can_review(author, author_role, Some(self.department_id), conflict) {
            return Err(ApprovalError::Forbidden);
        }
        self.available(reviewer.role, reviewer.user_id)
    }

    pub(crate) fn available(
        &self,
        role: Role,
        user: UserId,
    ) -> Result<ApproverKind, ApprovalError> {
        let kind = match role {
            Role::President => ApproverKind::President,
            Role::VicePresident => ApproverKind::VicePresident,
            Role::Treasurer | Role::DeptLead => ApproverKind::DeptLead,
            Role::Auditor | Role::Admin => return Err(ApprovalError::Forbidden),
        };
        let step = self
            .steps
            .iter()
            .find(|s| s.kind == kind)
            .ok_or(ApprovalError::Forbidden)?;
        if step.decision != ApprovalDecision::Pending || self.approved_by(user) {
            return Err(ApprovalError::AlreadyDecided);
        }
        Ok(kind)
    }

    pub(crate) fn record(
        &mut self,
        kind: ApproverKind,
        user: UserId,
        action: Decision<'_>,
        delegation: Option<DelegationMark>,
        at: u64,
    ) -> Result<DocumentStatus, ApprovalError> {
        let step = self
            .steps
            .iter_mut()
            .find(|s| s.kind == kind)
            .ok_or(ApprovalError::Forbidden)?;
        step.record(user, action)?;
        step.decided_at = Some(at);
        step.delegation = delegation;
        Ok(self.status())
    }
}

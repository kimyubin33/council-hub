//! The live inbox only uses the signed-in workspace and server-authorized targets.
mod render;
pub(crate) use render::date;
pub(crate) use render::markdown;
#[cfg(test)]
mod tests;
use core_approval::{Draft, ReviewTarget, Version};
use core_types::{
    ApprovalDecision, ApproverKind, DelegationId, DepartmentId, DocumentId, DocumentStatus, Role,
    UserId,
};
#[cfg(target_arch = "wasm32")]
pub use render::department_options;
pub(crate) use render::markdown_table;
use serde::Deserialize;
use std::collections::BTreeMap;
pub const TABS: [&str; 5] = ["내 차례", "진행 중", "통과", "반려", "내가 올린 것"];
pub const KINDS: [(&str, &str); 3] = [("plan", "기획서"), ("letter", "공문"), ("other", "기타")];

#[derive(Deserialize)]
pub struct Item {
    pub expense_amount: Option<String>,
    pub id: DocumentId,
    pub revision: i64,
    pub status: DocumentStatus,
    pub title: String,
    pub kind: String,
    pub department: Option<String>,
    pub department_id: Option<DepartmentId>,
    pub author: UserId,
    pub author_name: String,
    pub target: Option<ReviewTarget>,
    pub number: Option<usize>,
    pub submitted_at: Option<u64>,
    pub positions: Option<[ApproverKind; 2]>,
    pub decisions: Option<[ApprovalDecision; 2]>,
    pub pending_as: Option<ApproverKind>,
    pub delegation_id: Option<DelegationId>,
    pub delegate_for: Option<Role>,
}
impl Item {
    pub fn pending(&self, me: UserId) -> bool {
        self.author != me
            && self.status == DocumentStatus::InReview
            && self.target.is_some()
            && (self.pending_as.is_some() || self.delegation_id.is_some())
    }
    fn in_tab(&self, tab: usize, me: UserId) -> bool {
        match tab {
            0 => self.pending(me),
            1 => self.status == DocumentStatus::InReview,
            2 => self.status == DocumentStatus::Approved,
            3 => self.status == DocumentStatus::Rejected,
            _ => self.author == me,
        }
    }
}

#[derive(Deserialize)]
pub struct Comment {
    pub author_name: String,
    pub body: String,
    pub created_at: u64,
    pub version: core_types::DocumentVersionId,
    pub round: u32,
}

#[derive(Deserialize)]
pub struct File {
    pub opening: Option<core_accounting::opening::Opening>,
    pub expense: Option<Impact>,
    #[serde(default)]
    pub quotes: Vec<Quote>,
    #[serde(flatten)]
    pub item: Item,
    pub draft: Option<Draft>,
    pub versions: Vec<Version>,
    pub comments: Vec<Comment>,
    pub names: BTreeMap<UserId, String>,
}

#[derive(Deserialize)]
pub struct Quote {
    pub version: core_types::DocumentVersionId,
    pub number: usize,
    pub name: String,
}
#[derive(Deserialize)]
pub struct Impact {
    pub id: core_types::ExpenseId,
    pub name: String,
    pub amount: String,
    pub after: String,
    pub remaining: String,
    pub semester: u8,
}
impl Impact {
    pub fn amount(&self) -> core_types::Money {
        self.amount.parse().unwrap_or(core_types::Money::ZERO)
    }
    pub fn over(&self) -> bool {
        self.after.starts_with('-')
    }
}
impl File {
    pub fn consistent(&self, me: UserId) -> bool {
        if self.item.status == DocumentStatus::Draft {
            return self.item.author == me && self.draft.is_some() && self.item.target.is_none();
        }
        self.draft.is_none()
            && self.versions.last().is_some_and(|v| {
                Some(v.review.target) == self.item.target
                    && v.review.status() == self.item.status
                    && self.item.number == Some(v.number)
                    && self.item.department_id == Some(v.review.department_id)
            })
    }
    pub fn can_correct(&self, me: UserId) -> bool {
        self.item.pending(me)
            && matches!(
                self.item.pending_as,
                Some(ApproverKind::President | ApproverKind::VicePresident)
            )
            && self
                .versions
                .last()
                .is_some_and(|v| matches!(v.author_role, Role::President | Role::VicePresident))
    }
}

#[derive(Default)]
pub struct Editor {
    pub local: Option<String>,
    pub kind: String,
    pub id: Option<DocumentId>,
    pub revision: i64,
    pub draft: Draft,
    pub saved: Draft,
    pub saved_at: Option<u64>,
    pub checked: bool,
    pub preview: bool,
}
impl Editor {
    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }
    pub fn fields(&self) -> [(&'static str, bool); 3] {
        [
            (
                "제목",
                !self.draft.title.trim().is_empty()
                    && self.draft.title.chars().count() <= 200
                    && !self.draft.title.chars().any(char::is_control),
            ),
            ("담당 부서", self.draft.department_id.is_some()),
            (
                "본문",
                !self.draft.body.trim().is_empty()
                    && self.draft.body.chars().count() <= 20000
                    && !self.draft.body.contains('\0'),
            ),
        ]
    }
    pub fn complete(&self) -> bool {
        self.fields().iter().all(|(_, ok)| *ok) && self.draft.files.is_empty()
    }
    pub fn subject(&self) -> Option<core_types::workspace::ReviewSubject> {
        if !self.ready() {
            return None;
        }
        Some(core_types::workspace::ReviewSubject::Document {
            id: self.id?,
            revision: self.revision,
        })
    }
    pub fn ready(&self) -> bool {
        self.local.is_none()
            && self.id.is_some()
            && self.complete()
            && self.checked
            && !self.dirty()
    }
    pub fn saved(&mut self, id: DocumentId, revision: i64, sent: Draft, now: u64) {
        self.id = Some(id);
        self.revision = revision;
        self.saved = sent;
        self.saved_at = Some(now);
        self.checked = false;
    }
}

#[derive(Default)]
pub struct Desk {
    pub rows: Vec<Item>,
    pub file: Option<File>,
    pub editor: Option<Editor>,
    pub tab: usize,
    pub message: String,
    pub error: String,
    pub busy: bool,
    pub note: String,
    #[cfg(target_arch = "wasm32")]
    pub retry: Option<serde_json::Value>,
}
impl Desk {
    pub fn open(&mut self, file: File, me: UserId) -> Result<(), String> {
        if !file.consistent(me) {
            return Err("서류의 검토 회차와 내용이 일치하지 않습니다.".into());
        }
        self.editor = file.draft.as_ref().map(|draft| Editor {
            id: Some(file.item.id),
            kind: file.item.kind.clone(),
            revision: file.item.revision,
            draft: draft.clone(),
            saved: draft.clone(),
            ..Default::default()
        });
        self.file = Some(file);
        self.note.clear();
        Ok(())
    }
}

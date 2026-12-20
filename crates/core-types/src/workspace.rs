//! Read contracts shared by Axum, the desktop bridge and the Wasm renderer.
//! A workspace contains only the server's grants for one user and selected term.
use crate::{
    DepartmentId, FileId, Member, MessageId, RecordId, RecordKind, Role, RoomAccess, RoomId,
    RoomKind, TermId, UserId,
};
use serde::{Deserialize, Serialize};

/// A review can reference one saved draft or the non-financial description
/// of a new expense. It never accepts a document body, files or tool calls.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewSubject {
    Document {
        id: crate::DocumentId,
        revision: i64,
    },
    Expense {
        title: String,
        purpose: String,
        planned_on: String,
        budget_line_id: crate::BudgetLineId,
        item_names: Vec<String>,
        has_quote: bool,
    },
}

/// Advisory text has no authority to affect the approval state machine.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewAdvice {
    pub missing: String,
    pub attachments: String,
    pub budget: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Term {
    pub term_id: TermId,
    pub name: String,
    pub role: Role,
    pub archived: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Terms {
    pub terms: Vec<Term>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub member: Member,
    #[serde(default)]
    pub late_receipts: i64,
    pub menus: Vec<String>,
    pub read_only: bool,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomAction {
    ReadMessages,
    ReadFiles,
    WriteMessages,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: RoomId,
    pub kind: RoomKind,
    pub department_id: Option<DepartmentId>,
    pub name: String,
    pub access: RoomAccess,
    pub actions: Vec<RoomAction>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Rooms {
    pub rooms: Vec<Room>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub terms: Vec<Term>,
    pub profile: Profile,
    pub rooms: Vec<Room>,
}

impl Workspace {
    pub fn current(&self) -> Option<&Term> {
        self.terms
            .iter()
            .find(|term| term.term_id == self.profile.member.term_id)
    }

    /// Reject contradictory snapshots, for example a role changing between
    /// /terms, /me and /rooms. The server still authorizes every read.
    pub fn consistent(&self) -> bool {
        let Some(term) = self.current() else {
            return false;
        };
        let member = self.profile.member;
        let mut ids = std::collections::HashSet::new();
        let mut term_ids = std::collections::HashSet::new();
        term.role == member.role
            && term.archived == member.archived
            && self.terms.iter().all(|t| term_ids.insert(t.term_id))
            && self.profile.read_only == (member.archived || member.role == Role::Auditor)
            && self.rooms.iter().all(|r| {
                self.profile.menus.iter().any(|m| m == "rooms")
                    && ids.insert(r.id)
                    && r.access != RoomAccess::Denied
                    && !r.name.trim().is_empty()
                    && (r.kind == RoomKind::Department) == r.department_id.is_some()
                    && r.actions.contains(&RoomAction::ReadMessages)
                    && r.actions.contains(&RoomAction::ReadFiles)
                    && r.actions.contains(&RoomAction::WriteMessages)
                        == (r.access == RoomAccess::Write)
                    && (!self.profile.read_only || r.access == RoomAccess::Read)
            })
    }
}

// The webview selects a resource, never an arbitrary URL or bearer token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "resource", rename_all = "snake_case", deny_unknown_fields)]
pub enum Read {
    Messages {
        room_id: RoomId,
    },
    Files {
        room_id: RoomId,
    },
    Records {
        q: String,
        kind: Option<RecordKind>,
        cursor: Option<RecordId>,
    },
    Record {
        id: RecordId,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub room_id: RoomId,
    pub created_by: UserId,
    pub body: String,
    pub version: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub id: FileId,
    pub room_id: RoomId,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub id: RecordId,
    pub title: String,
    pub kind: RecordKind,
    pub version: i32,
    pub department: Option<String>,
    pub status: String,
    pub body: Option<String>,
    pub room_id: Option<RoomId>,
    pub actions: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Messages {
        messages: Vec<Message>,
    },
    Files {
        files: Vec<FileInfo>,
    },
    Records {
        records: Vec<Record>,
        next_cursor: Option<RecordId>,
    },
    Record(Record),
}

impl Response {
    pub fn matches(&self, request: &Read) -> bool {
        match (self, request) {
            (Self::Messages { messages }, Read::Messages { room_id }) => {
                messages.iter().all(|m| m.room_id == *room_id)
            }
            (Self::Files { files }, Read::Files { room_id }) => {
                files.iter().all(|f| f.room_id == *room_id)
            }
            (Self::Records { records, .. }, Read::Records { kind, .. }) => records
                .iter()
                .all(|r| kind.is_none_or(|k| r.kind == k) && r.body.is_none()),
            (Self::Record(r), Read::Record { id }) => r.id == *id && r.body.is_some(),
            _ => false,
        }
    }
}

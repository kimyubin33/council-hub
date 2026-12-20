//! Server-built membership facts. A client can display these grants, never supply them.
use crate::{DepartmentId, OrgId, Role, TermId, UserId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct Member {
    pub org_id: OrgId,
    pub term_id: TermId,
    pub user_id: UserId,
    pub role: Role,
    pub department_id: Option<DepartmentId>,
    pub archived: bool,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    Plaza,
    Executive,
    Finance,
    Department,
    Project,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomAccess {
    Denied,
    Read,
    Write,
}

impl Member {
    pub fn room_access(
        &self,
        room: RoomKind,
        department: Option<DepartmentId>,
        project_member: bool,
    ) -> RoomAccess {
        use Role::*;
        use RoomAccess::*;
        use RoomKind::*;
        let grant = match self.role {
            Admin => Denied,
            Auditor => Read,
            President | VicePresident if room == Finance => Read,
            President | VicePresident => Write,
            Treasurer | DeptLead => match room {
                Plaza => Write,
                Executive | Finance if self.role == Treasurer => Write,
                Department if department.is_some() && department == self.department_id => Write,
                Project if project_member => Write,
                _ => Denied,
            },
        };
        if self.archived && grant == Write {
            Read
        } else {
            grant
        }
    }

    pub fn can_read_records(&self) -> bool {
        self.role != Role::Admin
    }
    pub fn can_manage_accounts(&self) -> bool {
        !self.archived && self.role == Role::Admin
    }
    pub fn can_read_audit(&self) -> bool {
        self.role == Role::Auditor
    }

    pub fn can_post_ledger(&self, acting_as_delegate: bool, approved_this_expense: bool) -> bool {
        self.role == Role::Treasurer
            && !self.archived
            && !acting_as_delegate
            && !approved_this_expense
    }

    /// Eligibility for ordinary review. The approval workflow must still verify
    /// the actual step, round, document status and any formal delegation.
    pub fn can_review(
        &self,
        author: UserId,
        author_role: Role,
        department: Option<DepartmentId>,
        conflict: bool,
    ) -> bool {
        use Role::*;
        if self.archived || author == self.user_id || conflict {
            return false;
        }
        match self.role {
            President | VicePresident => self.role != author_role,
            Treasurer | DeptLead => {
                matches!(author_role, President | VicePresident)
                    && department.is_some()
                    && department == self.department_id
            }
            Auditor | Admin => false,
        }
    }
}

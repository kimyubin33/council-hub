//! Every term-scoped handler takes an Actor. The transaction keeps the session,
//! mandate and room grants stable from authorization through the business write.
pub(super) mod approval;
mod calendar;
mod chat;
mod cloud_chat;
mod council;
mod files;
mod hub;
pub(super) mod join;
pub(crate) mod meeting;
pub mod push;
mod records;
mod rooms;
mod rules;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request},
    http::{HeaderMap, request::Parts},
    routing::{MethodFilter, MethodRouter, get},
};
use core_types::{
    DepartmentId, FileId, Member, MessageId, RecordId, RecordKind, Role, RoomAccess, RoomId,
    RoomKind, TermId,
    workspace::{Profile, Term, Terms},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, Postgres, Transaction};
use std::collections::HashMap;
use uuid::Uuid;

use super::{Auth, AuthResult, DENIED, INTERNAL, INVALID, UNAUTHORIZED, sessions::Session};
use crate::HttpError;
const MISSING: HttpError = HttpError(core_types::ErrorCode::NotFound);

// A retry must identify exactly one operation, even when clients send two
// header fields with the same name but different capitalization.
fn request_key(headers: &HeaderMap) -> AuthResult<String> {
    let mut keys = headers.get_all("idempotency-key").iter();
    let key = keys
        .next()
        .and_then(|value| value.to_str().ok())
        .ok_or(INVALID)?;
    if keys.next().is_some() {
        return Err(INVALID);
    }
    Ok(super::nonempty(key, 128)?.to_owned())
}

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .merge(approval::routes())
        .merge(calendar::routes())
        .merge(cloud_chat::routes())
        .merge(hub::routes())
        .merge(join::routes())
        .merge(council::routes())
        .merge(rules::routes())
        .merge(meeting::routes())
        .route("/api/v1/terms", get(terms))
        .route("/api/v1/me", read(me))
        .route("/api/v1/rooms", read(rooms::list))
        .route(
            "/api/v1/rooms/{room_id}/messages",
            read(chat::messages).merge(write(MethodFilter::POST, chat::write)),
        )
        .route(
            "/api/v1/messages/{message_id}",
            write(MethodFilter::PATCH.or(MethodFilter::DELETE), chat::write),
        )
        .route("/api/v1/conversations", read(chat::unread))
        .route("/api/v1/rooms/{room_id}/chat-options", read(chat::options))
        .route(
            "/api/v1/messages/{message_id}/read",
            axum::routing::put(chat::seen),
        )
        .route(
            "/api/v1/messages/{message_id}/like",
            axum::routing::put(chat::like),
        )
        .merge(files::routes())
        .route(
            "/api/v1/push-device",
            write(MethodFilter::PUT, push::register),
        )
        .route("/api/v1/records", read(records::list))
        .route("/api/v1/records/{record_id}", read(records::detail))
        .route("/api/v1/search", read(records::search))
        .route("/api/v1/audit-log", read(audit_log))
}

// A handler cannot be registered through these helpers without taking the
// server-resolved actor. Only the term selector precedes term selection.
fn read<F: Future<Output = AuthResult> + Send + 'static>(
    handler: fn(Actor) -> F,
) -> MethodRouter<Option<Auth>> {
    get(handler)
}

fn write<F: Future<Output = AuthResult> + Send + 'static>(
    method: MethodFilter,
    handler: fn(Actor, Request) -> F,
) -> MethodRouter<Option<Auth>> {
    // A 4,000-character message may use up to 48,000 bytes in escaped JSON.
    // Keep the smaller authentication limit for all non-message routes.
    axum::routing::on(method, handler).layer(DefaultBodyLimit::max(64 * 1024))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Filters {
    month: Option<String>,
    from: Option<String>,
    to: Option<String>,
    format: Option<String>,
    term_id: Option<TermId>,
    kind: Option<RecordKind>,
    department_id: Option<DepartmentId>,
    q: Option<String>,
    cursor: Option<RecordId>,
    before_seq: Option<i64>,
    thread_id: Option<MessageId>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    join_id: Option<Uuid>,
    task_id: Option<Uuid>,
    event_id: Option<Uuid>,
    meeting_id: Option<core_types::MeetingId>,
    vote_id: Option<core_types::VoteId>,
    closing_id: Option<core_types::DocumentId>,
    statement_id: Option<core_types::StatementId>,
    entry_id: Option<core_types::JournalEntryId>,
    expense_id: Option<core_types::ExpenseId>,
    receipt_id: Option<core_types::ReceiptId>,
    quote_version: Option<core_types::DocumentVersionId>,
    budget_line_id: Option<core_types::BudgetLineId>,
    notification_id: Option<core_types::NotificationId>,
    document_id: Option<core_types::DocumentId>,
    delegation_id: Option<core_types::DelegationId>,
    room_id: Option<RoomId>,
    message_id: Option<MessageId>,
    file_id: Option<FileId>,
    file_version_id: Option<core_types::FileVersionId>,
    record_id: Option<RecordId>,
}

struct Actor {
    session_id: Uuid,
    tx: Transaction<'static, Postgres>,
    member: Member,
    grants: HashMap<Uuid, RoomAccess>,
    filters: Filters,
    target: Target,
}

impl Actor {
    fn org(&self) -> Uuid {
        self.member.org_id.into()
    }
    fn term(&self) -> Uuid {
        self.member.term_id.into()
    }
    fn user(&self) -> Uuid {
        self.member.user_id.into()
    }
    fn rooms(&self) -> Vec<Uuid> {
        self.grants.keys().copied().collect()
    }
    fn require_room(&self, write: bool) -> AuthResult<Uuid> {
        let id = Uuid::from(self.target.room_id.ok_or(INVALID)?);
        match self.grants.get(&id) {
            Some(RoomAccess::Write) => Ok(id),
            Some(RoomAccess::Read) if !write => Ok(id),
            _ => Err(DENIED),
        }
    }
}

impl Target {
    /// A direct URL may omit term_id. Never use an unscoped ID to resolve it.
    async fn resolve(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
        requested: Option<TermId>,
    ) -> AuthResult<Uuid> {
        if self.meeting_id.is_some() || self.vote_id.is_some() {
            let (term, room, id): (Uuid, Uuid, Uuid) = sqlx::query_as(
                "SELECT m.term_id,m.room_id,m.id FROM meetings m WHERE m.org_id=$1
                 AND (m.id=$2 OR EXISTS(SELECT FROM votes v WHERE v.id=$3 AND v.meeting_id=m.id))",
            )
            .bind(org)
            .bind(self.meeting_id.map(Uuid::from))
            .bind(self.vote_id.map(Uuid::from))
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(MISSING)?;
            if requested.is_some_and(|t| Uuid::from(t) != term) {
                return Err(MISSING);
            }
            self.room_id = Some(room.try_into().map_err(|_| INTERNAL)?);
            self.meeting_id = Some(id.try_into().map_err(|_| INTERNAL)?);
            return Ok(term);
        }
        let approval = if let Some(id) = self.closing_id {
            Some((
                "SELECT term_id FROM documents WHERE org_id=$1 AND id=$2 AND kind='closing'",
                Uuid::from(id),
            ))
        } else if let Some(id) = self.statement_id {
            Some((
                "SELECT term_id FROM bank_statements WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ))
        } else if let Some(id) = self.entry_id {
            Some((
                "SELECT term_id FROM ledger_scope WHERE org_id=$1 AND id=$2 AND term_id IS NOT NULL",
                Uuid::from(id),
            ))
        } else if let Some(id) = self.expense_id {
            Some((
                "SELECT term_id FROM expense_requests WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ))
        } else if let Some(id) = self.receipt_id {
            Some((
                "SELECT term_id FROM receipts WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ))
        } else if let Some(id) = self.budget_line_id {
            Some((
                "SELECT term_id FROM budget_lines WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ))
        } else {
            match (self.document_id, self.delegation_id) {
                (Some(id), None) => Some((
                    "SELECT term_id FROM documents WHERE org_id=$1 AND id=$2",
                    Uuid::from(id),
                )),
                (None, Some(id)) => Some((
                    "SELECT term_id FROM delegations WHERE org_id=$1 AND id=$2",
                    Uuid::from(id),
                )),
                (None, None) => None,
                _ => return Err(INVALID),
            }
        };
        if let Some((sql, id)) = approval {
            let term: Uuid = sqlx::query_scalar(sql)
                .bind(org)
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(MISSING)?;
            if requested.is_some_and(|t| Uuid::from(t) != term) {
                return Err(MISSING);
            }
            return Ok(term);
        }
        let (sql, id) = match (self.room_id, self.message_id, self.file_id, self.record_id) {
            (Some(id), None, None, None) => (
                "SELECT term_id,id FROM rooms WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ),
            (None, Some(id), None, None) => (
                "SELECT term_id,room_id FROM messages WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ),
            (None, None, Some(id), None) => (
                "SELECT term_id,room_id FROM files WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ),
            (None, None, None, Some(id)) => (
                "SELECT term_id,room_id FROM official_records WHERE org_id=$1 AND id=$2",
                Uuid::from(id),
            ),
            (None, None, None, None) => return requested.map(Uuid::from).ok_or(INVALID),
            _ => return Err(INVALID),
        };
        let (term, room): (Uuid, Uuid) = sqlx::query_as(sql)
            .bind(org)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(MISSING)?;
        if requested.is_some_and(|t| Uuid::from(t) != term) {
            return Err(MISSING);
        }
        self.room_id = Some(room.try_into().map_err(|_| INTERNAL)?);
        Ok(term)
    }
}

#[derive(FromRow)]
struct Mandate {
    id: Uuid,
    role: String,
    department_id: Option<Uuid>,
    archived: bool,
    totp_verified: bool,
}

impl FromRequestParts<Option<Auth>> for Actor {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Option<Auth>) -> AuthResult<Self> {
        let session = Session::from_request_parts(parts, state).await?;
        let auth = state.as_ref().ok_or(super::UNAVAILABLE)?;
        let Query(mut filters) = Query::<Filters>::try_from_uri(&parts.uri).map_err(|_| INVALID)?;
        if let Some(q) = filters.q.as_mut() {
            *q = super::nonempty(q, 120)?.to_owned();
        }
        let Path(target) = Path::<Target>::from_request_parts(parts, state)
            .await
            .map_err(|_| INVALID)?;
        Self::authorize(&auth.pool, session, filters, target).await
    }
}

impl Actor {
    async fn authorize(
        pool: &sqlx::PgPool,
        session: Session,
        filters: Filters,
        mut target: Target,
    ) -> AuthResult<Self> {
        let mut tx = pool.begin().await?;
        let term = target
            .resolve(&mut tx, session.org_id, filters.term_id)
            .await?;
        let mandate: Mandate = sqlx::query_as(
            "SELECT m.id,m.role,m.department_id,m.archived,s.totp_verified
             FROM accessible_memberships m JOIN sessions s ON (s.org_id,s.user_id)=(m.org_id,m.user_id)
             WHERE m.org_id=$1 AND m.user_id=$2 AND m.term_id=$3 AND s.id=$4
               AND s.revoked_at IS NULL AND s.last_used_at>clock_timestamp()-make_interval(days=>council_setting(s.org_id,'session_days'))
             FOR SHARE OF m,s",
        )
        .bind(session.org_id)
        .bind(session.user_id)
        .bind(term)
        .bind(session.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(if target.entry_id.is_some() || target.room_id.is_some() || target.document_id.is_some() || target.delegation_id.is_some() || target.budget_line_id.is_some() || target.receipt_id.is_some() || target.expense_id.is_some() {
            MISSING
        } else {
            DENIED
        })?;
        let role: Role =
            serde_json::from_value(Value::String(mandate.role)).map_err(|_| INTERNAL)?;
        if role.requires_totp() && !mandate.totp_verified {
            return Err(UNAUTHORIZED);
        }
        let member = Member {
            user_id: session.user_id.try_into().map_err(|_| INTERNAL)?,
            org_id: session.org_id.try_into().map_err(|_| INTERNAL)?,
            term_id: term.try_into().map_err(|_| INTERNAL)?,
            role,
            archived: mandate.archived,
            department_id: mandate
                .department_id
                .map(DepartmentId::try_from)
                .transpose()
                .map_err(|_| INTERNAL)?,
        };
        // Read only room identifiers and policy inputs. Names and content are
        // queried later with the authorized ID set, before filtering or limiting.
        let facts: Vec<(Uuid, String, Option<Uuid>, bool)> = sqlx::query_as(
            "SELECT r.id,r.kind,r.department_id,EXISTS(
                 SELECT FROM room_members rm WHERE rm.org_id=r.org_id AND rm.term_id=r.term_id
                 AND rm.room_id=r.id AND rm.membership_id=m.id AND rm.joined_at<=m.access_at
                 AND (rm.left_at IS NULL OR rm.left_at>m.access_at) FOR SHARE OF rm)
             FROM rooms r JOIN accessible_memberships m ON (r.org_id,r.term_id)=(m.org_id,m.term_id)
             WHERE m.id=$1 AND ($2::uuid IS NULL OR r.id=$2) FOR SHARE OF r",
        )
        .bind(mandate.id)
        .bind(target.room_id.map(Uuid::from))
        .fetch_all(&mut *tx)
        .await?;
        let mut grants = HashMap::new();
        for (id, kind, dept, joined) in facts {
            let kind: RoomKind =
                serde_json::from_value(Value::String(kind)).map_err(|_| INTERNAL)?;
            let department = dept
                .map(DepartmentId::try_from)
                .transpose()
                .map_err(|_| INTERNAL)?;
            let access = member.room_access(kind, department, joined);
            if access != RoomAccess::Denied {
                grants.insert(id, access);
            }
        }
        Ok(Self {
            session_id: session.id,
            tx,
            member,
            grants,
            filters,
            target,
        })
    }
}

/// Session-scoped selector. It returns only this account's permitted terms.
async fn terms(auth: Auth, session: Session) -> AuthResult {
    let rows: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT m.term_id,t.name,m.role,m.archived FROM accessible_memberships m
         JOIN terms t ON t.id=m.term_id AND t.org_id=m.org_id
         WHERE m.org_id=$1 AND m.user_id=$2 ORDER BY t.starts_on DESC,t.id",
    )
    .bind(session.org_id)
    .bind(session.user_id)
    .fetch_all(&auth.pool)
    .await?;
    let terms = rows
        .into_iter()
        .map(|(id, name, role, archived)| -> AuthResult<Term> {
            Ok(Term {
                term_id: id.try_into().map_err(|_| INTERNAL)?,
                name,
                role: serde_json::from_value(Value::String(role)).map_err(|_| INTERNAL)?,
                archived,
            })
        })
        .collect::<AuthResult<Vec<_>>>()?;
    Ok(Json(json!(Terms { terms })))
}

#[derive(FromRow, serde::Serialize)]
struct AuditEntry {
    seq: i64,
    action: String,
    target_type: String,
    target_id: Uuid,
    created_by: Option<Uuid>,
    created_at: String,
}

async fn audit_log(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_audit() {
        return Err(DENIED);
    }
    if actor.filters.before_seq.is_some_and(|v| v <= 0) {
        return Err(INVALID);
    }
    // Only term-scoped metadata. Never include authentication events, raw
    // before/after data or the contents of a private request.
    let mut entries: Vec<AuditEntry> = sqlx::query_as(
        r#"SELECT seq,action,target_type,target_id,created_by,
            to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS created_at
        FROM audit_log WHERE org_id=$1 AND term_id=$2 AND ($3::bigint IS NULL OR seq<$3)
        ORDER BY seq DESC LIMIT 51"#,
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.filters.before_seq)
    .fetch_all(&mut *actor.tx)
    .await?;
    let next = if entries.len() > 50 {
        entries.pop();
        entries.last().map(|e| e.seq)
    } else {
        None
    };
    Ok(Json(json!({"entries":entries,"next_before_seq":next})))
}

async fn me(mut actor: Actor) -> AuthResult {
    let member = actor.member;
    let mut menus = vec!["settings"];
    if member.can_read_records() {
        menus.extend(["rooms", "records"]);
    }
    if member.can_manage_accounts() {
        menus.push("accounts");
    }
    if member.can_read_audit() {
        menus.push("audit");
    }
    if !member.archived
        && matches!(
            member.role,
            Role::President | Role::VicePresident | Role::Treasurer | Role::DeptLead
        )
    {
        menus.extend(["reviews", "calendar", "ai"]);
    }
    if member.can_read_records() {
        menus.extend(["finance", "rules"]);
    }
    let late_receipts = if member.can_read_records() && !member.archived {
        sqlx::query_scalar("SELECT count(*) FROM receipts r WHERE r.org_id=$1 AND r.term_id=$2 AND r.late
            AND ($3 OR r.spender=$4) AND NOT EXISTS(SELECT FROM receipt_exclusions z WHERE z.receipt_id=r.id)
            AND NOT EXISTS(SELECT FROM receipt_checks c WHERE c.receipt_id=r.id AND c.reason IS NOT NULL)
            AND NOT EXISTS(SELECT FROM journal_entries j WHERE j.expense_id=r.expense_id)")
            .bind(actor.org()).bind(actor.term()).bind(member.role!=Role::DeptLead).bind(actor.user())
            .fetch_one(&mut *actor.tx).await?
    } else {
        0
    };
    Ok(Json(json!(Profile {
        member,
        late_receipts,
        menus: menus.into_iter().map(String::from).collect(),
        read_only: member.archived || member.role == Role::Auditor
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_require_one_nonempty_bounded_key() -> AuthResult<()> {
        let mut headers = HeaderMap::new();
        assert!(request_key(&headers).is_err());
        for invalid in ["   ", "a\tb", &"a".repeat(129)] {
            headers.insert("Idempotency-Key", invalid.parse().map_err(|_| INVALID)?);
            assert!(request_key(&headers).is_err());
        }
        let key = "a".repeat(128);
        headers.insert("Idempotency-Key", key.parse().map_err(|_| INVALID)?);
        assert_eq!(request_key(&headers)?, key);
        headers.append("idempotency-key", key.parse().map_err(|_| INVALID)?);
        assert!(request_key(&headers).is_err());
        Ok(())
    }
}

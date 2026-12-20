//! Room-only conversations. All reads and changes go through Actor, even
//! when the item is referenced via a reply, search, badge or attachment.
use super::*;
use axum::extract::FromRequest;
use core_types::UserId;
use serde::Serialize;
mod write;
pub(super) use write::{lock, write};

#[derive(Serialize)]
pub(super) struct Person {
    pub(super) id: Uuid,
    pub(super) name: String,
    role: Role,
}

#[derive(FromRow)]
struct Candidate {
    id: Uuid,
    name: String,
    role: String,
    department_id: Option<Uuid>,
    joined: bool,
}

// Always use the same policy as the room handler, including project dates.
async fn people(a: &mut Actor, room: Uuid) -> AuthResult<Vec<Person>> {
    members(a, room, false).await
}
pub(super) async fn members(a: &mut Actor, room: Uuid, meeting: bool) -> AuthResult<Vec<Person>> {
    let (kind, dept): (String, Option<Uuid>) =
        sqlx::query_as("SELECT kind,department_id FROM rooms WHERE id=$1")
            .bind(room)
            .fetch_one(&mut *a.tx)
            .await?;
    let kind: RoomKind = serde_json::from_value(json!(kind)).map_err(|_| INTERNAL)?;
    let dept = dept
        .map(DepartmentId::try_from)
        .transpose()
        .map_err(|_| INTERNAL)?;
    let rows: Vec<Candidate> = sqlx::query_as(
        "SELECT m.user_id AS id,u.name,m.role,m.department_id,
        EXISTS(SELECT FROM room_members rm WHERE rm.room_id=$3 AND rm.membership_id=m.id
        AND rm.joined_at<=m.access_at AND (rm.left_at IS NULL OR rm.left_at>m.access_at)) AS joined
        FROM accessible_memberships m JOIN users u ON u.id=m.user_id
        WHERE m.org_id=$1 AND m.term_id=$2 ORDER BY u.name,m.user_id",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(room)
    .fetch_all(&mut *a.tx)
    .await?;
    let mut out = Vec::new();
    for row in rows {
        let role = serde_json::from_value(json!(row.role)).map_err(|_| INTERNAL)?;
        let member = Member {
            user_id: UserId::try_from(row.id).map_err(|_| INTERNAL)?,
            role,
            department_id: row
                .department_id
                .map(DepartmentId::try_from)
                .transpose()
                .map_err(|_| INTERNAL)?,
            ..a.member
        };
        let grant = member.room_access(kind, dept, row.joined);
        if (if meeting {
            grant == RoomAccess::Write
        } else {
            grant != RoomAccess::Denied && row.id != a.user()
        }) && role != Role::Auditor
        {
            out.push(Person {
                id: row.id,
                name: row.name,
                role,
            });
        }
    }
    Ok(out)
}

pub(super) async fn options(mut a: Actor) -> AuthResult {
    let room = a.require_room(true)?;
    let people = people(&mut a, room).await?;
    let documents: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',v.id,'title',v.title,'number',v.number,'kind',d.kind)
        FROM document_versions v JOIN documents d ON d.id=v.document_id JOIN rooms r ON r.id=$3
        WHERE v.org_id=$1 AND v.term_id=$2 AND d.kind IN ('expense','plan','letter','other')
        AND (r.department_id IS NULL OR v.department_id=r.department_id)
        ORDER BY v.created_at DESC",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(room)
    .fetch_all(&mut *a.tx)
    .await?;
    let files: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',v.id,'name',f.name,'number',v.number,'file_id',f.id)
         FROM files f JOIN LATERAL (SELECT id,number FROM file_versions WHERE file_id=f.id
         ORDER BY number DESC LIMIT 1) v ON true
         WHERE f.room_id=$1 AND f.deleted_at IS NULL ORDER BY f.name,f.id",
    )
    .bind(room)
    .fetch_all(&mut *a.tx)
    .await?;
    Ok(Json(
        json!({"room_id":room,"people":people,"documents":documents,"files":files}),
    ))
}

pub(super) async fn messages(mut a: Actor) -> AuthResult {
    let room = a.require_room(false)?;
    if a.filters.before_seq.is_some_and(|v| v <= 0) {
        return Err(INVALID);
    }
    let mut messages: Vec<Value> = sqlx::query_scalar(include_str!("chat/page.sql"))
        .bind(room)
        .bind(a.user())
        .bind(a.filters.before_seq)
        .bind(&a.filters.q)
        .bind(a.filters.thread_id.map(Uuid::from))
        .bind(a.filters.department_id.map(Uuid::from))
        .fetch_all(&mut *a.tx)
        .await?;
    let more = messages.len() > 50;
    messages.truncate(50);
    let through: Option<i64> =
        sqlx::query_scalar("SELECT through_seq FROM room_reads WHERE room_id=$1 AND user_id=$2")
            .bind(room)
            .bind(a.user())
            .fetch_optional(&mut *a.tx)
            .await?;
    Ok(Json(
        json!({"room_id":room,"messages":messages,"more":more,"through":through.unwrap_or(0)}),
    ))
}

pub(super) async fn unread(mut a: Actor) -> AuthResult {
    let rooms: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('room_id',r.id,'name',r.name,'count',count(*),
            'mentions',count(*) FILTER (WHERE $2=ANY(m.mentions)),
            'last_mention',coalesce(max(m.seq) FILTER (WHERE $2=ANY(m.mentions)),0))
         FROM rooms r JOIN messages m ON m.room_id=r.id
         LEFT JOIN room_reads rr ON rr.room_id=r.id AND rr.user_id=$2
         JOIN LATERAL (SELECT deleted FROM message_versions WHERE message_id=m.id
             ORDER BY version DESC LIMIT 1) v ON true
         WHERE r.id=ANY($1) AND m.created_by<>$2 AND m.seq>coalesce(rr.through_seq,0)
             AND NOT v.deleted GROUP BY r.id ORDER BY max(m.seq) DESC",
    )
    .bind(a.rooms())
    .bind(a.user())
    .fetch_all(&mut *a.tx)
    .await?;
    Ok(Json(json!({"rooms":rooms})))
}

async fn finish(mut a: Actor, room: Uuid, id: Uuid, changed: bool) -> AuthResult {
    if changed {
        signal(&mut a, room).await?;
    }
    a.tx.commit().await?;
    Ok(Json(json!({"id":id,"room_id":room})))
}

pub(super) async fn signal(a: &mut Actor, room: Uuid) -> AuthResult<()> {
    sqlx::query(
        "INSERT INTO chat_changes(room_id) VALUES($1)
        ON CONFLICT(room_id) DO UPDATE SET revision=chat_changes.revision+1",
    )
    .bind(room)
    .execute(&mut *a.tx)
    .await?;
    Ok(())
}

pub(super) async fn seen(mut a: Actor) -> AuthResult {
    let room = a.require_room(false)?;
    if a.member.archived || a.member.role == Role::Auditor {
        return Err(DENIED);
    }
    let id = Uuid::from(a.target.message_id.ok_or(INVALID)?);
    let change = sqlx::query(
        "INSERT INTO room_reads(room_id,user_id,through_seq)
        SELECT room_id,$2,seq FROM messages WHERE room_id=$1 AND id=$3
        ON CONFLICT(room_id,user_id) DO UPDATE SET through_seq=excluded.through_seq
        WHERE room_reads.through_seq<excluded.through_seq",
    )
    .bind(room)
    .bind(a.user())
    .bind(id)
    .execute(&mut *a.tx)
    .await?;
    finish(a, room, id, change.rows_affected() > 0).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reaction {
    active: bool,
}

pub(super) async fn like(mut a: Actor, Json(input): Json<Reaction>) -> AuthResult {
    let room = a.require_room(true)?;
    let id = Uuid::from(a.target.message_id.ok_or(INVALID)?);
    write::lock(&mut a, room).await?;
    if write::deleted(&mut a, id).await? {
        return Err(MISSING);
    }
    let sql = if input.active {
        "INSERT INTO message_likes(message_id,user_id) VALUES ($1,$2) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM message_likes WHERE message_id=$1 AND user_id=$2"
    };
    let result = sqlx::query(sql)
        .bind(id)
        .bind(a.user())
        .execute(&mut *a.tx)
        .await?;
    finish(a, room, id, result.rows_affected() > 0).await
}

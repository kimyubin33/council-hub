use axum::Json;
use core_types::{
    RoomAccess,
    workspace::{Room, RoomAction, Rooms},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use super::{Actor, AuthResult, INTERNAL};

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    let rows: Vec<(Uuid, String, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id,kind,name,department_id FROM rooms
         WHERE org_id=$1 AND term_id=$2 AND id=ANY($3)
         ORDER BY CASE kind WHEN 'plaza' THEN 1 WHEN 'executive' THEN 2
               WHEN 'finance' THEN 3 WHEN 'department' THEN 4 ELSE 5 END,name,id",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.rooms())
    .fetch_all(&mut *actor.tx)
    .await?;
    let rooms = rows
        .into_iter()
        .map(|(id, kind, name, dept)| -> AuthResult<Room> {
            let access = actor.grants[&id];
            let mut actions = vec![RoomAction::ReadMessages, RoomAction::ReadFiles];
            if access == RoomAccess::Write {
                actions.push(RoomAction::WriteMessages);
            }
            Ok(Room {
                id: id.try_into().map_err(|_| INTERNAL)?,
                kind: serde_json::from_value(Value::String(kind)).map_err(|_| INTERNAL)?,
                name,
                department_id: dept
                    .map(TryInto::try_into)
                    .transpose()
                    .map_err(|_| INTERNAL)?,
                access,
                actions,
            })
        })
        .collect::<AuthResult<Vec<_>>>()?;
    Ok(Json(json!(Rooms { rooms })))
}

#[derive(FromRow, Serialize)]
pub(super) struct Message {
    id: Uuid,
    room_id: Uuid,
    created_by: Uuid,
    body: String,
    version: i32,
}

pub(super) async fn visible_messages(
    actor: &mut Actor,
    room: Option<Uuid>,
) -> AuthResult<Vec<Message>> {
    Ok(sqlx::query_as(
        "SELECT m.id,m.room_id,m.created_by,v.body,v.version FROM messages m
         JOIN rooms r ON (r.org_id,r.term_id,r.id)=(m.org_id,m.term_id,m.room_id)
         JOIN LATERAL (SELECT version,body,deleted FROM message_versions WHERE message_id=m.id
            ORDER BY version DESC LIMIT 1) v ON true
         WHERE NOT v.deleted AND m.org_id=$1 AND m.term_id=$2 AND m.room_id=ANY($3)
           AND ($4::uuid IS NULL OR m.room_id=$4)
           AND ($5::text IS NULL OR strpos(lower(v.body),lower($5))>0)
           AND ($6::uuid IS NULL OR r.department_id=$6)
         ORDER BY m.created_at DESC,m.id DESC LIMIT 50",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.rooms())
    .bind(room)
    .bind(&actor.filters.q)
    .bind(actor.filters.department_id.map(Uuid::from))
    .fetch_all(&mut *actor.tx)
    .await?)
}

#[derive(FromRow, Serialize)]
pub(super) struct FileInfo {
    id: Uuid,
    room_id: Uuid,
    name: String,
    created_by: Uuid,
}

pub(super) async fn visible_files(
    actor: &mut Actor,
    room: Option<Uuid>,
) -> AuthResult<Vec<FileInfo>> {
    Ok(sqlx::query_as(
        "SELECT f.id,f.room_id,f.name,f.created_by FROM files f
         JOIN rooms r ON (r.org_id,r.term_id,r.id)=(f.org_id,f.term_id,f.room_id)
         WHERE f.org_id=$1 AND f.term_id=$2 AND f.room_id=ANY($3) AND f.deleted_at IS NULL
           AND ($4::uuid IS NULL OR f.room_id=$4)
           AND ($5::uuid IS NULL OR f.id=$5)
           AND ($6::text IS NULL OR strpos(lower(f.name),lower($6))>0)
           AND ($7::uuid IS NULL OR r.department_id=$7)
         ORDER BY f.created_at DESC,f.id DESC LIMIT 50",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.rooms())
    .bind(room)
    .bind(actor.target.file_id.map(Uuid::from))
    .bind(&actor.filters.q)
    .bind(actor.filters.department_id.map(Uuid::from))
    .fetch_all(&mut *actor.tx)
    .await?)
}

use super::super::super::CONFLICT;
use super::*;
use axum::http::Method;
use core_types::{DocumentVersionId, FileVersionId};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Links {
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<UserId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_version: Option<FileVersionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document_version: Option<DocumentVersionId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    body: String,
    version: Option<i32>,
    #[serde(default)]
    links: Links,
}

pub(in super::super) async fn lock(a: &mut Actor, room: Uuid) -> AuthResult<()> {
    // Sequence order must agree with commit order in this room, otherwise a
    // slower transaction could appear below an already acknowledged cursor.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("chat/{room}"))
        .execute(&mut *a.tx)
        .await?;
    Ok(())
}
pub(super) async fn deleted(a: &mut Actor, id: Uuid) -> AuthResult<bool> {
    sqlx::query_scalar(
        "SELECT deleted FROM message_versions WHERE message_id=$1 ORDER BY version DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(MISSING)
}

async fn create(a: &mut Actor, room: Uuid, links: Links) -> AuthResult<Uuid> {
    let parent = links.reply_to.map(Uuid::from);
    if let Some(id) = parent {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM messages WHERE room_id=$1 AND id=$2 AND reply_to IS NULL)",
        )
        .bind(room)
        .bind(id)
        .fetch_one(&mut *a.tx)
        .await?;
        if !valid || deleted(a, id).await? {
            return Err(MISSING);
        }
    }
    let mentions: Vec<Uuid> = links.mentions.into_iter().map(Into::into).collect();
    if !mentions.is_empty() {
        let allowed = people(a, room).await?;
        if mentions
            .iter()
            .enumerate()
            .any(|(i, id)| mentions[..i].contains(id) || !allowed.iter().any(|p| p.id == *id))
        {
            return Err(INVALID);
        }
    }
    let file = links.file_version.map(Uuid::from);
    if let Some(id) = file {
        sqlx::query(
            "SELECT f.id FROM files f JOIN file_versions v ON v.file_id=f.id
            WHERE f.room_id=$1 AND v.id=$2 AND f.deleted_at IS NULL FOR SHARE OF f",
        )
        .bind(room)
        .bind(id)
        .fetch_optional(&mut *a.tx)
        .await?
        .ok_or(MISSING)?;
    }
    let doc = links.document_version.map(Uuid::from);
    if let Some(id) = doc {
        sqlx::query("SELECT v.id FROM rooms r JOIN document_versions v ON (v.org_id,v.term_id)=(r.org_id,r.term_id)
            JOIN documents d ON d.id=v.document_id WHERE r.id=$1 AND v.id=$2
            AND d.kind IN ('expense','plan','letter','other')
            AND (r.department_id IS NULL OR r.department_id=v.department_id)")
            .bind(room).bind(id).fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
    }
    let (meeting, position) = super::super::meeting::chat_context(a, room).await?;
    Ok(sqlx::query_scalar("INSERT INTO messages(org_id,term_id,room_id,created_by,reply_to,mentions,file_version,document_version,created_at,meeting_id,agenda_number)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp(),$9,$10) RETURNING id")
        .bind(a.org()).bind(a.term()).bind(room).bind(a.user()).bind(parent).bind(mentions)
        .bind(file).bind(doc).bind(meeting).bind(position).fetch_one(&mut *a.tx).await?)
}

#[derive(FromRow)]
struct Prior {
    message_id: Uuid,
    room_id: Uuid,
    version: i32,
    body: String,
    context: Value,
    deleted: bool,
}

pub(in super::super) async fn write(mut a: Actor, req: Request) -> AuthResult {
    let room = a.require_room(true)?;
    let (org, term, user) = (a.org(), a.term(), a.user());
    let editing = a.target.message_id.map(Uuid::from);
    let remove = req.method() == Method::DELETE;
    if let Some(id) = editing {
        let author: Uuid =
            sqlx::query_scalar("SELECT created_by FROM messages WHERE room_id=$1 AND id=$2")
                .bind(room)
                .bind(id)
                .fetch_optional(&mut *a.tx)
                .await?
                .ok_or(MISSING)?;
        if author != user {
            return Err(DENIED);
        }
    }
    let key = request_key(req.headers())?;
    let Json(input) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        Json::<Input>::from_request(req, &()),
    )
    .await
    .map_err(|_| INVALID)?
    .map_err(|_| INVALID)?;
    let context = json!(input.links);
    let version = input.version.unwrap_or(0).checked_add(1).ok_or(INVALID)?;
    let body = match (remove, input.body.trim()) {
        (true, "") => "삭제된 메시지입니다.",
        (true, _) => return Err(INVALID),
        (false, "") if input.links.file_version.is_some() => "파일을 공유했습니다.",
        (false, "") if input.links.document_version.is_some() => "서류를 공유했습니다.",
        (false, s) => s,
    };
    if body.is_empty()
        || body.chars().count() > 4000
        || body.contains('\0')
        || input.links.mentions.len() > 32
        || editing.is_some() != input.version.is_some()
        || editing.is_some() && (version < 2 || context != json!({}))
    {
        return Err(INVALID);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("{term}/{user}/{key}"))
        .execute(&mut *a.tx)
        .await?;
    let previous: Option<Prior> = sqlx::query_as(
        "SELECT v.message_id,m.room_id,v.version,v.body,v.context,v.deleted
        FROM message_versions v JOIN messages m ON m.id=v.message_id
        WHERE v.org_id=$1 AND v.term_id=$2 AND v.created_by=$3 AND v.request_key=$4",
    )
    .bind(org)
    .bind(term)
    .bind(user)
    .bind(&key)
    .fetch_optional(&mut *a.tx)
    .await?;
    if let Some(p) = previous {
        if room != p.room_id
            || p.version != version
            || p.body != body
            || p.context != context
            || p.deleted != remove
            || editing.is_some_and(|id| id != p.message_id)
        {
            return Err(CONFLICT);
        }
        return Ok(Json(
            json!({"id":p.message_id,"version":version,"room_id":room}),
        ));
    }
    lock(&mut a, room).await?;
    let (id, action) = if let Some(id) = editing {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM messages m
            JOIN meetings t ON t.id=m.meeting_id WHERE m.id=$1
            AND ($2 OR t.phase<>'live' OR m.meeting_event IS NOT NULL))
            OR EXISTS(SELECT FROM rule_notices WHERE message_id=$1)",
        )
        .bind(id)
        .bind(remove)
        .fetch_one(&mut *a.tx)
        .await?;
        if blocked {
            return Err(DENIED);
        }
        let (current,gone):(i32,bool)=sqlx::query_as("SELECT version,deleted FROM message_versions WHERE message_id=$1 ORDER BY version DESC LIMIT 1")
            .bind(id).fetch_one(&mut *a.tx).await?;
        if gone || current != version - 1 {
            return Err(CONFLICT);
        }
        (
            id,
            if remove {
                "MESSAGE_DELETED"
            } else {
                "MESSAGE_EDITED"
            },
        )
    } else {
        (create(&mut a, room, input.links).await?, "MESSAGE_CREATED")
    };
    sqlx::query("INSERT INTO message_versions(org_id,term_id,message_id,version,body,request_key,created_by,context,deleted)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(org).bind(term).bind(id).bind(version).bind(body).bind(key).bind(user).bind(context).bind(remove)
        .execute(&mut *a.tx).await?;
    sqlx::query("INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id,before_state,after_state)
        VALUES ($1,$2,$3,$4,'message',$5,CASE WHEN $6::int>1 THEN jsonb_build_object('version',$6-1) END,
                 jsonb_build_object('version',$6))")
        .bind(org).bind(term).bind(user).bind(action).bind(id).bind(version).execute(&mut *a.tx).await?;
    signal(&mut a, room).await?;
    a.tx.commit().await?;
    Ok(Json(json!({"id":id,"version":version,"room_id":room})))
}

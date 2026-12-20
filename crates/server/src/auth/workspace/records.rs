use axum::Json;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use super::{Actor, AuthResult, DENIED, INVALID, MISSING, rooms};

#[derive(FromRow)]
struct Record {
    id: Uuid,
    room_id: Uuid,
    kind: String,
    title: String,
    status: String,
    department_id: Option<Uuid>,
    department: Option<String>,
    version: i32,
    published_at: String,
    body: Option<String>,
}

impl Record {
    fn public_fields(self, actor: &Actor) -> Value {
        let mut record = json!({
            "id":self.id,"kind":self.kind,"title":self.title,"status":self.status,
            "department_id":self.department_id,"department":self.department,
            "version":self.version,"published_at":self.published_at,"actions":["read"]
        });
        if let Some(body) = self.body {
            record["body"] = json!(body);
        }
        if actor.grants.contains_key(&self.room_id) {
            record["room_id"] = json!(self.room_id);
            record["actions"] = json!(["read", "open_room"]);
        }
        record
    }
}

async fn page(actor: &mut Actor) -> AuthResult<Value> {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let kind = actor.filters.kind.map(|k| json!(k));
    // A cursor can refer only to another published row in the selected scope.
    // Fetch one extra row so the final page never advertises a phantom page.
    let mut rows: Vec<Record> = sqlx::query_as(
        r#"SELECT r.id,r.room_id,r.kind,r.title,r.status,r.department_id,r.department,r.version,
            to_char(r.published_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS published_at,
            NULL::text AS body
        FROM official_records r
        WHERE r.org_id=$1 AND r.term_id=$2
          AND ($3::text IS NULL OR r.kind=$3)
          AND ($4::uuid IS NULL OR r.department_id=$4)
          AND ($5::text IS NULL OR strpos(lower(r.title),lower($5))>0)
          AND ($6::uuid IS NULL OR (r.published_at,r.id) < (
            SELECT c.published_at,c.id FROM official_records c
            WHERE c.org_id=$1 AND c.term_id=$2 AND c.id=$6))
        ORDER BY r.published_at DESC,r.id DESC LIMIT 51"#,
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(kind.as_ref().and_then(Value::as_str))
    .bind(actor.filters.department_id.map(Uuid::from))
    .bind(&actor.filters.q)
    .bind(actor.filters.cursor.map(Uuid::from))
    .fetch_all(&mut *actor.tx)
    .await?;
    let cursor = if rows.len() > 50 {
        rows.pop();
        rows.last().map(|r| r.id)
    } else {
        None
    };
    let records: Vec<_> = rows.into_iter().map(|r| r.public_fields(actor)).collect();
    Ok(json!({"records":records,"next_cursor":cursor}))
}

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    Ok(Json(page(&mut actor).await?))
}

pub(super) async fn detail(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(MISSING);
    }
    let id = Uuid::from(actor.target.record_id.ok_or(INVALID)?);
    let row: Record = sqlx::query_as(
        r#"SELECT id,room_id,kind,title,status,department_id,department,version,body,
            to_char(published_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS published_at
        FROM official_records WHERE org_id=$1 AND term_id=$2 AND id=$3"#,
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(id)
    .fetch_optional(&mut *actor.tx)
    .await?
    .ok_or(MISSING)?;
    Ok(Json(row.public_fields(&actor)))
}

pub(super) async fn search(mut actor: Actor) -> AuthResult {
    if actor.filters.q.is_none() {
        return Err(INVALID);
    }
    let mut result = page(&mut actor).await?;
    // Room matches are separate from the paged official list.
    if actor.filters.kind.is_none() && actor.filters.cursor.is_none() {
        result["messages"] = json!(rooms::visible_messages(&mut actor, None).await?);
        result["files"] = json!(rooms::visible_files(&mut actor, None).await?);
    }
    Ok(Json(result))
}

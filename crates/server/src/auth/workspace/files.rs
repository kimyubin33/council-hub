//! Room grants are resolved before reading names, links or storage objects.
mod write;
use super::super::{CONFLICT, UNAVAILABLE};
use super::{Actor, Auth, AuthResult, INTERNAL, INVALID, MISSING, approval, request_key};
use crate::storage::FileStore;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request},
    routing::{get, post},
};
use data_encoding::BASE64;
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .route(
            "/api/v1/rooms/{room_id}/files",
            get(list)
                .post(write::upload)
                .layer(DefaultBodyLimit::max(140 * 1024 * 1024)),
        )
        .route("/api/v1/rooms/{room_id}/folders", post(write::folder))
        .route("/api/v1/files/{file_id}", get(detail).delete(write::trash))
        .route("/api/v1/files/{file_id}/versions", get(detail))
        .route(
            "/api/v1/files/{file_id}/versions/{file_version_id}",
            get(download),
        )
        .route("/api/v1/files/{file_id}/restore", post(write::restore))
        .route("/api/v1/files/{file_id}/links", post(write::link))
}

async fn usage(a: &mut Actor) -> AuthResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(size_bytes),0)::bigint FROM file_versions WHERE org_id=$1 AND id=object_id")
        .bind(a.org()).fetch_one(&mut *a.tx).await?)
}

async fn metadata(a: &mut Actor, room: Uuid) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar(
    "SELECT jsonb_build_object('id',f.id,'name',f.name,'room_id',f.room_id,'parent',f.parent_id,
            'folder',f.folder,'revision',f.revision,'created_by',f.created_by,'author',u.name,
            'updated',to_char(coalesce(f.updated_at,f.created_at) AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
            'expires',to_char(f.expires_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
            'version',coalesce(v.number,0),'size',coalesce(v.size_bytes,0),
            'protected',EXISTS(SELECT FROM evidence_files WHERE file_id=f.id))
        FROM files f LEFT JOIN LATERAL (SELECT number,size_bytes,created_by FROM file_versions
            WHERE file_id=f.id ORDER BY number DESC LIMIT 1) v ON true
        JOIN users u ON u.id=coalesce(v.created_by,f.created_by)
        WHERE f.org_id=$1 AND f.term_id=$2 AND f.room_id=$3 AND ($4::uuid IS NULL OR f.id=$4)
          AND (f.expires_at IS NULL OR f.expires_at>clock_timestamp())
          AND ($5::text IS NULL OR strpos(lower(f.name),lower($5))>0)
        ORDER BY f.folder DESC,f.name,f.id")
        .bind(a.org()).bind(a.term()).bind(room).bind(a.target.file_id.map(Uuid::from))
        .bind(&a.filters.q).fetch_all(&mut *a.tx).await?)
}

async fn list(mut a: Actor, Extension(store): Extension<FileStore>) -> AuthResult {
    let room = a.require_room(false)?;
    let (files, trash): (Vec<_>, Vec<_>) = metadata(&mut a, room)
        .await?
        .into_iter()
        .partition(|v| v["expires"].is_null());
    let used = usage(&mut a).await?;
    let edit = a.require_room(true).is_ok();
    a.tx.commit().await?;
    Ok(Json(
        json!({"room_id":room,"files":files,"trash":trash,"edit":edit,"used":used,
        "quota":store.quota_bytes,"max_bytes":store.max_bytes,"days":store.trash_days}),
    ))
}

async fn detail(mut a: Actor) -> AuthResult {
    let room = a.require_room(false)?;
    let id = Uuid::from(a.target.file_id.ok_or(INVALID)?);
    let mut item = metadata(&mut a, room).await?.pop().ok_or(MISSING)?;
    let versions:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('id',v.id,'number',v.number,'size',v.size_bytes,
             'digest',encode(v.digest,'hex'),'author',u.name,'restored_from',v.restored_from,
             'date',to_char(v.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'))
         FROM file_versions v JOIN users u ON u.id=v.created_by WHERE file_id=$1 ORDER BY number DESC")
        .bind(id).fetch_all(&mut *a.tx).await?;
    let links:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('title',d.title,'number',d.number,'version',v.number,
        'expense',e.id,'document',d.id,'digest',encode(v.digest,'hex'))
        FROM file_links l JOIN file_versions v ON v.id=l.version_id
        JOIN document_versions d ON d.id=l.document_version LEFT JOIN expense_requests e ON e.version_id=d.id
        WHERE l.file_id=$1 ORDER BY l.created_at DESC")
        .bind(id).fetch_all(&mut *a.tx).await?;
    let targets: Vec<Value> = if a.require_room(true).is_ok() && item["expires"].is_null() {
        sqlx::query_scalar(
            "SELECT jsonb_build_object('id',v.id,'number',v.number,'title',v.title,'kind',d.kind)
          FROM document_versions v JOIN documents d ON d.id=v.document_id JOIN rooms r ON r.id=$3
          WHERE v.org_id=$1 AND v.term_id=$2 AND d.kind IN ('expense','plan','letter','other')
          AND (r.department_id IS NULL OR v.department_id=r.department_id)
          ORDER BY v.created_at DESC",
        )
        .bind(a.org())
        .bind(a.term())
        .bind(room)
        .fetch_all(&mut *a.tx)
        .await?
    } else {
        Vec::new()
    };
    item["versions"] = json!(versions);
    item["links"] = json!(links);
    item["targets"] = json!(targets);
    a.tx.commit().await?;
    Ok(Json(item))
}

async fn download(mut a: Actor, Extension(store): Extension<FileStore>) -> AuthResult {
    let room = a.require_room(false)?;
    let id = Uuid::from(a.target.file_id.ok_or(INVALID)?);
    let version = Uuid::from(a.target.file_version_id.ok_or(INVALID)?);
    let (name, bytes) = verified(&mut a, &store, room, id, version).await?;
    a.tx.commit().await?;
    Ok(Json(
        json!({"room_id":room,"id":id,"version_id":version,"name":name,"data":BASE64.encode(&bytes)}),
    ))
}

// New links and restorations must start from a verified original too.
pub(super) async fn verified(
    a: &mut Actor,
    store: &FileStore,
    room: Uuid,
    id: Uuid,
    version: Uuid,
) -> AuthResult<(String, axum::body::Bytes)> {
    let (object,size,hash,name):(Uuid,i64,Vec<u8>,String)=sqlx::query_as(
        "SELECT v.object_id,v.size_bytes,v.digest,f.name FROM files f JOIN file_versions v ON v.file_id=f.id
        WHERE f.org_id=$1 AND f.term_id=$2 AND f.room_id=$3 AND f.id=$4 AND v.id=$5
        AND f.deleted_at IS NULL FOR SHARE OF f")
        .bind(a.org()).bind(a.term()).bind(room).bind(id).bind(version)
        .fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
    let bytes = tokio::time::timeout(
        Duration::from_secs(90),
        store.backend.get(a.org(), object, size),
    )
    .await
    .map_err(|_| UNAVAILABLE)?
    .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as i64 != size || digest(&SHA256, &bytes).as_ref() != hash {
        return Err(CONFLICT);
    }
    Ok((name, bytes))
}

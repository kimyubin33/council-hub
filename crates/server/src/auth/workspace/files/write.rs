use super::*;
use approval::replay::Submission;
use axum::extract::FromRequest;
use core_types::{DocumentVersionId, FileId, FileVersionId};
use serde::Deserialize;

#[derive(Clone, Copy)]
enum Op {
    Upload,
    Folder,
    Trash,
    Restore,
    Link,
}
macro_rules! handler {
    ($name:ident,$op:ident) => {
        pub(super) async fn $name(
            a: Actor,
            Extension(store): Extension<FileStore>,
            req: Request,
        ) -> AuthResult {
            execute(a, store, req, Op::$op).await
        }
    };
}
handler!(upload, Upload);
handler!(folder, Folder);
handler!(trash, Trash);
handler!(restore, Restore);
handler!(link, Link);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    parent: Option<FileId>,
    data: Option<String>,
    existing: Option<FileId>,
    revision: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    revision: i64,
    version: Option<FileVersionId>,
    document: Option<DocumentVersionId>,
}

struct Outcome {
    id: Uuid,
    action: &'static str,
    version: Option<Uuid>,
    upload: Option<Vec<u8>>,
}

async fn execute(mut a: Actor, store: FileStore, req: Request, op: Op) -> AuthResult {
    let room = a.require_room(true)?;
    let key = request_key(req.headers())?;
    let route = format!("{} {}", req.method(), req.uri().path());
    let Json(body) = tokio::time::timeout(
        Duration::from_secs(90),
        Json::<Value>::from_request(req, &()),
    )
    .await
    .map_err(|_| INVALID)?
    .map_err(|_| INVALID)?;
    let submission = Submission::with_tag(key, "RoomFile", &route, &body)?;
    // Serialize the organisation's quota check, name reservation and version allocation.
    let (org, user) = (a.org(), a.user());
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,41))")
        .bind(org.to_string())
        .execute(&mut *a.tx)
        .await?;
    if let Some(receipt) = submission.previous(&mut a).await? {
        a.tx.commit().await?;
        return Ok(Json(receipt));
    }
    let outcome = match op {
        Op::Folder | Op::Upload => {
            create(
                &mut a,
                &store,
                room,
                matches!(op, Op::Folder),
                serde_json::from_value(body).map_err(|_| INVALID)?,
            )
            .await?
        }
        _ => {
            update(
                &mut a,
                &store,
                room,
                op,
                serde_json::from_value(body).map_err(|_| INVALID)?,
            )
            .await?
        }
    };
    let id = outcome.id;
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM files WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *a.tx)
        .await?;
    let receipt = json!({"id":id,"room_id":room,"revision":revision,"version_id":outcome.version});
    let audit =
        json!({"room_id":room,"revision":revision,"version_id":outcome.version,"actor":user});
    approval::audit(&mut a, outcome.action, "file", id, None, &audit).await?;
    submission.save(&mut a, &receipt).await?;
    if let Some(bytes) = outcome.upload {
        let object = outcome.version.ok_or(INTERNAL)?;
        tokio::time::timeout(
            Duration::from_secs(90),
            store.backend.put(org, object, bytes.into()),
        )
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    }
    a.tx.commit().await?;
    Ok(Json(receipt))
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s == s.trim()
        && !s.ends_with('.')
        && s.chars().count() <= 160
        && !s
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

async fn create(
    a: &mut Actor,
    store: &FileStore,
    room: Uuid,
    folder: bool,
    r: Create,
) -> AuthResult<Outcome> {
    if !valid_name(&r.name) || folder == r.data.is_some() || (folder && r.existing.is_some()) {
        return Err(INVALID);
    }
    let parent = r.parent.map(Uuid::from);
    if let Some(pid) = parent {
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM files WHERE id=$1 AND room_id=$2 AND folder AND deleted_at IS NULL)")
            .bind(pid).bind(room).fetch_one(&mut *a.tx).await?;
        if !valid {
            return Err(MISSING);
        }
    }
    let current:Option<(Uuid,i64,bool)>=sqlx::query_as("SELECT id,revision,folder FROM files WHERE room_id=$1 AND parent_id IS NOT DISTINCT FROM $2
        AND lower(name)=lower($3) AND deleted_at IS NULL FOR UPDATE")
        .bind(room).bind(parent).bind(&r.name).fetch_optional(&mut *a.tx).await?;
    let id = match (current, r.existing, r.revision) {
        (None, None, None) => {
            sqlx::query_scalar(
                "INSERT INTO files(org_id,term_id,room_id,created_by,name,parent_id,folder)
            VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id",
            )
            .bind(a.org())
            .bind(a.term())
            .bind(room)
            .bind(a.user())
            .bind(&r.name)
            .bind(parent)
            .bind(folder)
            .fetch_one(&mut *a.tx)
            .await?
        }
        (Some((id, rev, false)), Some(expected), Some(given))
            if id == Uuid::from(expected) && rev == given && !folder =>
        {
            bump(a, id).await?;
            id
        }
        _ => return Err(CONFLICT),
    };
    let Some(data) = r.data else {
        return Ok(Outcome {
            id,
            action: "FOLDER_CREATED",
            version: None,
            upload: None,
        });
    };
    let bytes = BASE64.decode(data.as_bytes()).map_err(|_| INVALID)?;
    let size = bytes.len() as i64;
    if !(1..=store.max_bytes).contains(&size) {
        return Err(INVALID);
    }
    if usage(a).await? > store.quota_bytes - size {
        return Err(CONFLICT);
    }
    let version = Uuid::now_v7();
    sqlx::query("INSERT INTO file_versions(id,org_id,term_id,file_id,object_id,number,size_bytes,digest,created_by)
        SELECT $1,$2,$3,$4,$1,coalesce(max(number),0)+1,$5,$6,$7 FROM file_versions WHERE file_id=$4")
        .bind(version).bind(a.org()).bind(a.term()).bind(id).bind(size).bind(digest(&SHA256,&bytes).as_ref()).bind(a.user())
        .execute(&mut *a.tx).await?;
    Ok(Outcome {
        id,
        action: "FILE_UPLOADED",
        version: Some(version),
        upload: Some(bytes),
    })
}

async fn bump(a: &mut Actor, id: Uuid) -> AuthResult<()> {
    sqlx::query("UPDATE files SET revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
        .bind(id)
        .execute(&mut *a.tx)
        .await?;
    Ok(())
}

async fn update(
    a: &mut Actor,
    store: &FileStore,
    room: Uuid,
    op: Op,
    r: Change,
) -> AuthResult<Outcome> {
    let id = Uuid::from(a.target.file_id.ok_or(INVALID)?);
    let (revision, trashed, folder): (i64, bool, bool) = sqlx::query_as(
        "SELECT revision,deleted_at IS NOT NULL,folder FROM files WHERE id=$1 AND room_id=$2
           AND (expires_at IS NULL OR expires_at>clock_timestamp()) FOR UPDATE",
    )
    .bind(id)
    .bind(room)
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(MISSING)?;
    if revision != r.revision {
        return Err(CONFLICT);
    }
    let mut version = r.version.map(Uuid::from);
    if !trashed
        && let Some(source) = version
        && matches!(op, Op::Restore | Op::Link)
    {
        verified(a, store, room, id, source).await?;
    }
    let action = match (op, trashed, version, r.document) {
        (Op::Trash, false, None, None) => {
            let changed = sqlx::query(
                "UPDATE files SET deleted_at=now(),expires_at=now()+make_interval(days=>$2)
              WHERE id=$1 AND NOT EXISTS(SELECT FROM evidence_files WHERE file_id=$1)
              AND NOT EXISTS(SELECT FROM files WHERE parent_id=$1)",
            )
            .bind(id)
            .bind(store.trash_days)
            .execute(&mut *a.tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(CONFLICT);
            }
            "FILE_TRASHED"
        }
        (Op::Restore, true, None, None) => {
            sqlx::query("UPDATE files SET deleted_at=NULL,expires_at=NULL WHERE id=$1")
                .bind(id)
                .execute(&mut *a.tx)
                .await?;
            "FILE_RESTORED"
        }
        (Op::Restore, false, Some(source), None) if !folder => {
            let new = Uuid::now_v7();
            let change=sqlx::query("INSERT INTO file_versions(id,org_id,term_id,file_id,object_id,number,size_bytes,digest,created_by,restored_from)
                SELECT $1,org_id,term_id,file_id,object_id,(SELECT max(number)+1 FROM file_versions WHERE file_id=$2),
                       size_bytes,digest,$3,number FROM file_versions WHERE file_id=$2 AND id=$4
                       AND number<(SELECT max(number) FROM file_versions WHERE file_id=$2)")
                .bind(new).bind(id).bind(a.user()).bind(source).execute(&mut *a.tx).await?;
            if change.rows_affected() != 1 {
                return Err(CONFLICT);
            }
            version = Some(new);
            "FILE_VERSION_RESTORED"
        }
        (Op::Link, false, Some(source), Some(doc)) if !folder => {
            let linked=sqlx::query("INSERT INTO file_links(org_id,term_id,file_id,version_id,document_version,created_by)
                SELECT v.org_id,v.term_id,v.file_id,v.id,d.id,$1 FROM file_versions v
                JOIN document_versions d ON d.org_id=v.org_id AND d.term_id=v.term_id
                JOIN documents p ON p.id=d.document_id JOIN rooms r ON r.id=$2
                WHERE v.file_id=$3 AND v.id=$4 AND d.id=$5 AND p.kind IN ('expense','plan','letter','other')
                AND (r.department_id IS NULL OR r.department_id=d.department_id)")
                .bind(a.user()).bind(room).bind(id).bind(source).bind(Uuid::from(doc)).execute(&mut *a.tx).await?;
            if linked.rows_affected() != 1 {
                return Err(MISSING);
            }
            "FILE_LINKED"
        }
        _ => return Err(CONFLICT),
    };
    bump(a, id).await?;
    Ok(Outcome {
        id,
        action,
        version,
        upload: None,
    })
}

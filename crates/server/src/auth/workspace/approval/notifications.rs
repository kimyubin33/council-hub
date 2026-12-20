//! The inbox is the durable delivery queue. A WebSocket only signals a new
//! snapshot, so a disconnected device can recover from the same API.
use super::*;
use core_approval::Document;
use core_types::DocumentStatus;
use sqlx::PgPool;

pub(super) async fn outcome(actor: &mut Actor, doc: &Document) -> AuthResult<()> {
    let kind = match doc.status() {
        DocumentStatus::Approved => "approved",
        DocumentStatus::Rejected => "rejected",
        _ => return Ok(()),
    };
    let target = doc.versions().last().ok_or(INTERNAL)?.review.target;
    sqlx::query(
        "INSERT INTO notifications(org_id,term_id,recipient,version_id,round,kind)
        VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(version_id,round,recipient,kind) DO NOTHING",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(Uuid::from(doc.author()))
    .bind(Uuid::from(target.version))
    .bind(target.round as i32)
    .bind(kind)
    .execute(&mut *actor.tx)
    .await?;
    Ok(())
}

// Called under the term lock, in the same transaction as decisions and changes
// to the delegation book. A reassigned seat may return to its original holder.
pub(super) async fn reconcile(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
    state: &Timeline,
) -> AuthResult<()> {
    let mut pending = Vec::new();
    let book = &state.book;
    for item in store::pending(db, org, term).await? {
        let doc = item.doc;
        let review = &doc.versions().last().ok_or(INTERNAL)?.review;
        let target = review.target;
        for member in &state.members {
            let conflict = item.conflicts.contains(&Uuid::from(member.user_id));
            let direct = doc.pending_for(book, member, target, conflict).is_ok();
            let acting = book.active().is_some_and(|d| {
                doc.pending_as_delegate(book, d.id, member, target, conflict)
                    .is_ok()
            });
            if direct || acting {
                pending.push(
                    json!({"recipient":member.user_id,"version_id":target.version,
                    "round":target.round,"due":book.reminder_due(review.requested_at)}),
                );
            }
        }
    }
    sqlx::query(include_str!("reconcile.sql"))
        .bind(org)
        .bind(term)
        .bind(Value::Array(pending))
        .execute(db)
        .await?;
    Ok(())
}

async fn sweep_term(pool: &PgPool, org: Uuid, term: Uuid) -> AuthResult<()> {
    let mut tx = pool.begin().await?;
    let mut state = Timeline::load(&mut tx, org, term).await?;
    if !state.members.is_empty() && state.book.now() < state.closes_at {
        state.refresh_notifications = true;
        state.save(&mut tx, None).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// One restart-safe tick. Isolate failures and release the term lock between terms.
pub async fn sweep_notifications(pool: &PgPool) -> Result<(), HttpError> {
    let terms: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT DISTINCT org_id,term_id FROM current_memberships ORDER BY org_id,term_id",
    )
    .fetch_all(pool)
    .await?;
    let mut result = Ok(());
    for (org, term) in terms {
        if let Err(error) = sweep_term(pool, org, term).await {
            result = Err(error);
        }
    }
    result
}

pub(super) fn allowed(actor: &Actor) -> AuthResult<()> {
    if actor.member.archived || matches!(actor.member.role, Role::Admin | Role::Auditor) {
        return Err(DENIED);
    }
    Ok(())
}

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    allowed(&actor)?;
    let (org, term, user) = (actor.org(), actor.term(), actor.user());
    let mut state = Timeline::load(&mut actor.tx, org, term).await?;
    state.refresh_notifications = true;
    state.save(&mut actor.tx, None).await?;
    // Only immutable public titles, never drafts, feedback or rejection reasons.
    let items:Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',n.id,'document_id',v.document_id,'title',v.title,
            'number',v.number,'round',n.round,'kind',n.kind,'read',n.read_at IS NOT NULL,
            'resolved',n.resolved_at IS NOT NULL,'created_at',floor(extract(epoch FROM n.created_at))::bigint)
         FROM notifications n JOIN document_versions v ON (v.org_id,v.term_id,v.id)=(n.org_id,n.term_id,n.version_id)
         WHERE n.org_id=$1 AND n.term_id=$2 AND n.recipient=$3 ORDER BY n.id DESC")
        .bind(org).bind(term).bind(user).fetch_all(&mut *actor.tx).await?;
    actor.tx.commit().await?;
    let unread = items
        .iter()
        .filter(|i| i["read"] == false && i["resolved"] == false)
        .count();
    Ok(Json(json!({"notifications":items,"unread":unread})))
}

pub(super) async fn mark_read(mut actor: Actor) -> AuthResult {
    allowed(&actor)?;
    let id = actor.target.notification_id.ok_or(INVALID)?;
    // Serialize the per-inbox change marker with the transaction that publishes
    // requests and results, even when this device reads a different row.
    let term = actor.term();
    Timeline::lock(&mut actor.tx, term).await?;
    let updated = sqlx::query(
        "UPDATE notifications SET changed_id=CASE WHEN read_at IS NULL THEN uuidv7() ELSE changed_id END,
            read_at=coalesce(read_at,clock_timestamp())
         WHERE org_id=$1 AND term_id=$2 AND recipient=$3 AND id=$4")
        .bind(actor.org()).bind(actor.term()).bind(actor.user()).bind(Uuid::from(id))
        .execute(&mut *actor.tx).await?;
    if updated.rows_affected() == 0 {
        return Err(MISSING);
    }
    actor.tx.commit().await?;
    Ok(Json(json!({"id":id,"read":true})))
}

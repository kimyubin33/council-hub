//! Organisation policy is applied only from the immutable submitted version.
//! The server chooses the author, routing, effective values and document text.
use super::*;
use core_approval::{Document, Draft, Matter};
use core_types::{DocumentId, DocumentVersionId};
use serde::{Deserialize, Serialize};

#[derive(sqlx::FromRow, Serialize)]
struct Setting {
    key: String,
    label: String,
    unit: String,
    minimum: i32,
    maximum: i32,
    current: i32,
    revision: i32,
    pending: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    key: String,
    revision: i32,
    value: i32,
    reason: String,
}

// Term lock is always taken first. Two overlapping terms still share one
// effective account policy. Never let a stale screen overwrite a newer value.
async fn lock(actor: &mut Actor) -> AuthResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,27))")
        .bind(actor.org().to_string())
        .execute(&mut *actor.tx)
        .await?;
    Ok(())
}

async fn catalogue(actor: &mut Actor) -> AuthResult<Vec<Setting>> {
    Ok(sqlx::query_as(
        "SELECT d.*,council_setting($1,d.key) AS current,
            coalesce((SELECT max(revision) FROM setting_applications
                      WHERE org_id=$1 AND key=d.key),0) AS revision,
            EXISTS (SELECT FROM setting_proposals p
                JOIN terms t ON (t.org_id,t.id)=(p.org_id,p.term_id)
                WHERE p.org_id=$1 AND p.key=d.key AND t.closed_at IS NULL
                  AND (now() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on
                  AND EXISTS (SELECT FROM approval_steps WHERE version_id=p.version_id AND decision='Pending')
                  AND NOT EXISTS (SELECT FROM approval_steps WHERE version_id=p.version_id AND decision='Rejected')
            ) AS pending FROM setting_definitions d ORDER BY d.key")
        .bind(actor.org()).fetch_all(&mut *actor.tx).await?)
}

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    if actor.member.archived
        || !matches!(
            actor.member.role,
            Role::President | Role::VicePresident | Role::Admin | Role::Auditor
        )
    {
        return Err(DENIED);
    }
    let (org, term) = (actor.org(), actor.term());
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    lock(&mut actor).await?;
    let settings = catalogue(&mut actor).await?;
    // A standalone administrator can follow their own changes without gaining
    // access to the general inbox, official records, rooms or review comments.
    let history: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',v.document_id,'key',p.key,'previous',p.previous,
           'proposed',p.proposed,'reason',p.reason,'created_at',r.requested_at,
           'president',a.decision,'vice',b.decision,'rejection',coalesce(a.reason,b.reason),
           'applied',x.version_id IS NOT NULL)
         FROM setting_proposals p JOIN document_versions v ON v.id=p.version_id
         JOIN approval_rounds r ON r.version_id=v.id AND r.round=1
         JOIN approval_steps a ON a.version_id=v.id AND a.round=1 AND a.kind='President'
         JOIN approval_steps b ON b.version_id=v.id AND b.round=1 AND b.kind='VicePresident'
         LEFT JOIN setting_applications x ON x.version_id=v.id
         WHERE p.org_id=$1 AND p.term_id=$2 AND ($3::uuid IS NULL OR v.created_by=$3)
           AND ($4::uuid IS NULL OR (NOT $5 AND NOT EXISTS (
              SELECT FROM document_conflicts c WHERE c.document_id=v.document_id AND c.user_id=$4)))
         ORDER BY v.id DESC",
    )
    .bind(org)
    .bind(term)
    .bind((actor.member.role == Role::Admin).then(|| actor.user()))
    .bind(matches!(actor.member.role, Role::President | Role::VicePresident).then(|| actor.user()))
    .bind(
        state
            .book
            .active()
            .is_some_and(|m| m.absent == actor.member.user_id),
    )
    .fetch_all(&mut *actor.tx)
    .await?;
    let suspended = state.book.active().is_some();
    let can_request = actor.member.can_manage_accounts() && !suspended;
    state.finish_read(actor).await?;
    Ok(Json(
        json!({"settings":settings,"changes":history,"can_request":can_request,"suspended":suspended}),
    ))
}

pub(super) async fn propose(
    actor: &mut Actor,
    book: &Delegations,
    body: Value,
) -> AuthResult<Value> {
    let request: Request = input(body)?;
    let reason = nonempty(&request.reason, 500)?;
    book.require_allowed(Matter::SettingsChange)?;
    lock(actor).await?;
    let field = catalogue(actor)
        .await?
        .into_iter()
        .find(|s| s.key == request.key)
        .ok_or(INVALID)?;
    if field.revision != request.revision || field.pending {
        return Err(CONFLICT);
    }
    if !(field.minimum..=field.maximum).contains(&request.value) || request.value == field.current {
        return Err(INVALID);
    }
    // Council-wide requests go to the finance department, including bootstrap
    // organisations where the first treasurer has yet to join.
    let department: Uuid = sqlx::query_scalar(
        "SELECT d.id FROM departments d WHERE d.org_id=$1 AND d.term_id=$2 AND
           (d.name='총무부' OR EXISTS (SELECT FROM current_memberships m WHERE
              m.department_id=d.id AND m.role='TREASURER'))
         ORDER BY (d.name='총무부') DESC,d.id LIMIT 1 FOR SHARE",
    )
    .bind(actor.org())
    .bind(actor.term())
    .fetch_optional(&mut *actor.tx)
    .await?
    .ok_or(CONFLICT)?;
    let title = format!("{} 변경 요청", field.label);
    // A single indented line renders the supplied reason literally, even in Markdown.
    let draft = Draft {
        title,
        body: format!(
            "**변경 전**　{}{}\n\n**변경 후**　{}{}\n\n**적용 범위**　학생회 전체 계정\n\n**변경 사유**\n\n    {}",
            field.current, field.unit, request.value, field.unit, reason
        ),
        department_id: Some(department.try_into().map_err(|_| INTERNAL)?),
        files: Vec::new(),
    };
    let id = DocumentId::generate();
    let mut doc = Document::for_matter(id, &actor.member, Matter::SettingsChange, draft)?;
    let target = doc.submit(book, &actor.member, DocumentVersionId::generate())?;
    sqlx::query(
        "INSERT INTO documents(id,org_id,term_id,created_by,kind,matter)
                 VALUES($1,$2,$3,$4,'settings','SettingsChange')",
    )
    .bind(Uuid::from(id))
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.user())
    .execute(&mut *actor.tx)
    .await?;
    store::submit(actor, id, doc.versions().last().ok_or(INTERNAL)?).await?;
    sqlx::query("INSERT INTO setting_proposals(version_id,org_id,term_id,key,revision,previous,proposed,reason)
          VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(Uuid::from(target.version)).bind(actor.org()).bind(actor.term()).bind(&field.key)
        .bind(field.revision).bind(field.current).bind(request.value).bind(reason)
        .execute(&mut *actor.tx).await?;
    let result = documents::receipt(&doc, 1);
    audit(
        actor,
        "SETTING_PROPOSED",
        "document",
        id.into(),
        Some(json!({"key":field.key,"value":field.current})),
        &json!({"key":field.key,"value":request.value,"target":target}),
    )
    .await?;
    Ok(result)
}

pub(super) async fn apply(actor: &mut Actor, doc: &Document) -> AuthResult<()> {
    lock(actor).await?;
    let target = doc.versions().last().ok_or(INTERNAL)?.review.target;
    let (key, previous, proposed, revision): (String, i32, i32, i32) = sqlx::query_as(
        "SELECT key,previous,proposed,revision FROM setting_proposals
         WHERE org_id=$1 AND term_id=$2 AND version_id=$3",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(Uuid::from(target.version))
    .fetch_one(&mut *actor.tx)
    .await?;
    // The database checks both named officers against the live roster and
    // rejects stale revisions. Failure rolls back the signature and receipt.
    sqlx::query(
        "INSERT INTO setting_applications(org_id,key,revision,version_id) VALUES($1,$2,$3,$4)",
    )
    .bind(actor.org())
    .bind(&key)
    .bind(revision + 1)
    .bind(Uuid::from(target.version))
    .execute(&mut *actor.tx)
    .await
    .map_err(|e| match e.as_database_error() {
        Some(db) if db.is_check_violation() => CONFLICT,
        _ => HttpError::from(e),
    })?;
    if key == "session_days" {
        // Increasing the limit must never revive a token that already expired.
        sqlx::query(
            "UPDATE sessions SET revoked_at=clock_timestamp() WHERE org_id=$1
            AND revoked_at IS NULL AND last_used_at<=clock_timestamp()-make_interval(days=>$2)",
        )
        .bind(actor.org())
        .bind(previous.min(proposed))
        .execute(&mut *actor.tx)
        .await?;
    }
    audit(
        actor,
        "SETTING_APPLIED",
        "document",
        doc.id().into(),
        Some(json!({"key":key,"value":previous,"revision":revision})),
        &json!({"key":key,"value":proposed,"revision":revision+1,"target":target}),
    )
    .await
}

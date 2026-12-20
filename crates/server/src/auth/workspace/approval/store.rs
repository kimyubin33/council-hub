use super::*;
use core_approval::{Document, Draft, Review, Version};
use core_types::DocumentId;

#[derive(sqlx::FromRow)]
struct Row {
    expense_amount: Option<i64>,
    id: Uuid,
    created_by: Uuid,
    author_name: String,
    department: Option<String>,
    kind: String,
    matter: String,
    revision: i64,
    draft: Option<Value>,
    conflict: bool,
    conflicts: Option<Vec<Uuid>>,
    versions: Value,
}

pub(super) struct Stored {
    pub expense_amount: Option<i64>,
    pub author_name: String,
    pub department: Option<String>,
    pub doc: Document,
    pub kind: String,
    pub revision: i64,
    pub conflict: bool,
    pub conflicts: Vec<Uuid>,
}

pub async fn history(actor: &mut Actor, id: Option<DocumentId>) -> AuthResult<Vec<Stored>> {
    let (org, term, user) = (actor.org(), actor.term(), actor.user());
    documents(&mut actor.tx, org, term, Some(user), id).await
}

pub async fn pending(db: &mut PgConnection, org: Uuid, term: Uuid) -> AuthResult<Vec<Stored>> {
    documents(db, org, term, None, None).await
}

async fn documents(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
    user: Option<Uuid>,
    id: Option<DocumentId>,
) -> AuthResult<Vec<Stored>> {
    let rows: Vec<Row> = sqlx::query_as(include_str!("history.sql"))
        .bind(org)
        .bind(term)
        .bind(id.map(Uuid::from))
        .bind(user)
        .fetch_all(db)
        .await?;
    rows.into_iter()
        .map(|row| {
            let doc = Document::restore(
                stored(json!(row.id))?,
                org.try_into().map_err(|_| INTERNAL)?,
                term.try_into().map_err(|_| INTERNAL)?,
                stored(json!(row.created_by))?,
                stored(json!(row.matter))?,
                row.draft.map(stored).transpose()?,
                stored(row.versions)?,
            )
            .map_err(|_| INTERNAL)?;
            Ok(Stored {
                expense_amount: row.expense_amount,
                author_name: row.author_name,
                department: row.department,
                doc,
                kind: row.kind,
                revision: row.revision,
                conflict: row.conflict,
                conflicts: row.conflicts.unwrap_or_default(),
            })
        })
        .collect()
}

pub async fn load(actor: &mut Actor, id: DocumentId) -> AuthResult<Stored> {
    history(actor, Some(id)).await?.pop().ok_or(MISSING)
}

pub async fn lock(actor: &mut Actor, id: DocumentId) -> AuthResult<Stored> {
    sqlx::query("SELECT id FROM documents WHERE org_id=$1 AND term_id=$2 AND id=$3 FOR UPDATE")
        .bind(actor.org())
        .bind(actor.term())
        .bind(Uuid::from(id))
        .fetch_optional(&mut *actor.tx)
        .await?
        .ok_or(MISSING)?;
    load(actor, id).await
}

pub async fn create(
    actor: &mut Actor,
    id: DocumentId,
    kind: &str,
    draft: &Draft,
) -> AuthResult<()> {
    sqlx::query(
        "INSERT INTO documents(id,org_id,term_id,created_by,kind,draft)
        VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(Uuid::from(id))
    .bind(actor.org())
    .bind(actor.term())
    .bind(actor.user())
    .bind(kind)
    .bind(json!(draft))
    .execute(&mut *actor.tx)
    .await?;
    Ok(())
}

pub async fn update_draft(actor: &mut Actor, doc: &Document, revision: i64) -> AuthResult<i64> {
    sqlx::query_scalar("UPDATE documents SET draft=$4,revision=revision+1
        WHERE org_id=$1 AND term_id=$2 AND id=$3 AND revision=$5 AND created_by=$6 RETURNING revision")
        .bind(actor.org()).bind(actor.term()).bind(Uuid::from(doc.id())).bind(doc.draft().map(|d|json!(d)))
        .bind(revision).bind(actor.user()).fetch_optional(&mut *actor.tx).await?.ok_or(CONFLICT)
}

pub async fn submit(actor: &mut Actor, id: DocumentId, v: &Version) -> AuthResult<()> {
    sqlx::query(
        "INSERT INTO document_versions(org_id,term_id,document_id,id,number,created_by,
        author_role,department_id,title,body) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(Uuid::from(id))
    .bind(Uuid::from(v.review.target.version))
    .bind(v.number as i32)
    .bind(actor.user())
    .bind(json!(v.author_role).as_str().ok_or(INTERNAL)?)
    .bind(v.content.department_id.map(Uuid::from))
    .bind(&v.content.title)
    .bind(&v.content.body)
    .execute(&mut *actor.tx)
    .await?;
    round(actor, &v.review).await
}

pub async fn round(actor: &mut Actor, r: &Review) -> AuthResult<()> {
    let (org, term, version, n) = (
        actor.org(),
        actor.term(),
        Uuid::from(r.target.version),
        r.target.round as i32,
    );
    sqlx::query("INSERT INTO approval_rounds(org_id,term_id,version_id,round,department_id,requested_at,corrected_by)
        VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(org).bind(term).bind(version).bind(n).bind(Uuid::from(r.department_id))
        .bind(r.requested_at as i64).bind(r.corrected_by.map(Uuid::from)).execute(&mut *actor.tx).await?;
    sqlx::query(
        "INSERT INTO approval_steps(org_id,term_id,version_id,round,position,kind)
        VALUES($1,$2,$3,$4,1,$5),($1,$2,$3,$4,2,$6)",
    )
    .bind(org)
    .bind(term)
    .bind(version)
    .bind(n)
    .bind(json!(r.steps[0].kind).as_str().ok_or(INTERNAL)?)
    .bind(json!(r.steps[1].kind).as_str().ok_or(INTERNAL)?)
    .execute(&mut *actor.tx)
    .await?;
    Ok(())
}

pub async fn decide(actor: &mut Actor, r: &Review) -> AuthResult<()> {
    let step = r
        .steps
        .iter()
        .find(|s| s.reviewer == Some(actor.member.user_id))
        .ok_or(INTERNAL)?;
    let updated=sqlx::query("UPDATE approval_steps SET reviewer=$6,decision=$7,reason=$8,
        delegation_id=$9,decided_at=to_timestamp($10)
        WHERE org_id=$1 AND term_id=$2 AND version_id=$3 AND round=$4 AND kind=$5 AND decision='Pending'")
        .bind(actor.org()).bind(actor.term()).bind(Uuid::from(r.target.version)).bind(r.target.round as i32)
        .bind(json!(step.kind).as_str().ok_or(INTERNAL)?).bind(actor.user())
        .bind(json!(step.decision).as_str().ok_or(INTERNAL)?)
        .bind(&step.reason).bind(step.delegation.map(|d|Uuid::from(d.id)))
        .bind(step.decided_at.ok_or(INTERNAL)? as f64).execute(&mut *actor.tx).await?;
    if updated.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    Ok(())
}

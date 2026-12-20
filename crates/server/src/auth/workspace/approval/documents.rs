use super::*;
use core_approval::{Decision, Document, Draft, ReviewTarget, Version};
use core_types::{DelegationId, DepartmentId, DocumentStatus};
use serde::Deserialize;
use store::Stored;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    kind: String,
    draft: Draft,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    revision: i64,
    title: Option<String>,
    body: Option<String>,
    department_id: Option<DepartmentId>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    revision: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    target: ReviewTarget,
    department_id: DepartmentId,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vote {
    target: ReviewTarget,
    delegation_id: Option<DelegationId>,
    reason: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Comment {
    target: ReviewTarget,
    body: String,
}

async fn department(actor: &mut Actor, id: DepartmentId) -> AuthResult<()> {
    if matches!(actor.member.role, Role::Treasurer | Role::DeptLead)
        && actor.member.department_id != Some(id)
    {
        return Err(DENIED);
    }
    sqlx::query("SELECT id FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3 FOR SHARE")
        .bind(actor.org())
        .bind(actor.term())
        .bind(Uuid::from(id))
        .fetch_optional(&mut *actor.tx)
        .await?
        .ok_or(INVALID)?;
    Ok(())
}

async fn validate(actor: &mut Actor, draft: &Draft) -> AuthResult<()> {
    if !draft.files.is_empty()
        || draft.title.chars().any(char::is_control)
        || draft.title.chars().count() > 200
        || draft.body.chars().count() > 20000
        || draft.body.contains('\0')
    {
        return Err(INVALID);
    }
    if let Some(id) = draft.department_id {
        department(actor, id).await?;
    }
    Ok(())
}

fn latest(doc: &Document) -> AuthResult<&Version> {
    doc.versions().last().ok_or(CONFLICT)
}

pub(super) fn receipt(doc: &Document, revision: i64) -> Value {
    let mut result = json!({"id":doc.id(),"revision":revision,"status":doc.status()});
    if doc.draft().is_none()
        && let Some(v) = doc.versions().last()
    {
        result["target"] = json!(v.review.target);
        result["number"] = json!(v.number);
        result["department_id"] = json!(v.review.department_id);
        result["decisions"] = json!(v.review.steps.each_ref().map(|s| s.decision));
    }
    result
}

pub async fn change(
    actor: &mut Actor,
    book: &mut Delegations,
    cmd: Command,
    body: Value,
) -> AuthResult<Value> {
    if matches!(cmd, Command::Create) {
        let Create { draft, kind } = input(body)?;
        if !matches!(kind.as_str(), "plan" | "letter" | "other") {
            return Err(INVALID);
        }
        validate(actor, &draft).await?;
        let id = stored(json!(Uuid::now_v7()))?;
        let doc = Document::new(id, &actor.member, draft)?;
        store::create(actor, id, &kind, doc.draft().ok_or(INTERNAL)?).await?;
        let result = receipt(&doc, 1);
        audit(
            actor,
            "DOCUMENT_CREATED",
            "document",
            id.into(),
            None,
            &result,
        )
        .await?;
        return Ok(result);
    }
    let id = actor.target.document_id.ok_or(INVALID)?;
    let Stored {
        mut doc,
        mut revision,
        conflict,
        kind,
        ..
    } = store::lock(actor, id).await?;
    if matches!(
        kind.as_str(),
        "budget" | "expense" | "loss" | "supplement" | "closing" | "opening"
    ) && !matches!(cmd, Command::Approve | Command::Reject | Command::Comment)
    {
        return Err(DENIED);
    }
    let author = actor.member.user_id == doc.author();
    if !author
        && (doc.draft().is_some()
            || matches!(cmd, Command::Edit | Command::Revise | Command::Submit))
    {
        return Err(DENIED);
    }
    let before = receipt(&doc, revision);
    let action = match cmd {
        Command::Edit => {
            let edit: Edit = input(body)?;
            if edit.revision != revision {
                return Err(CONFLICT);
            }
            let mut draft = doc.draft().cloned().ok_or(CONFLICT)?;
            if let Some(title) = edit.title {
                draft.title = title;
            }
            if let Some(text) = edit.body {
                draft.body = text;
            }
            if let Some(dept) = edit.department_id {
                draft.department_id = Some(dept);
            }
            validate(actor, &draft).await?;
            doc.edit(&actor.member, draft)?;
            revision = store::update_draft(actor, &doc, revision).await?;
            "DOCUMENT_EDITED"
        }
        Command::Revise => {
            doc.revise(&actor.member, input(body)?)?;
            revision = store::update_draft(actor, &doc, revision).await?;
            "DOCUMENT_REVISED"
        }
        Command::Submit => {
            let data: Submit = input(body)?;
            if data.revision != revision {
                return Err(CONFLICT);
            }
            validate(actor, doc.draft().ok_or(CONFLICT)?).await?;
            doc.submit(book, &actor.member, stored(json!(Uuid::now_v7()))?)?;
            revision = store::update_draft(actor, &doc, revision).await?;
            store::submit(actor, id, latest(&doc)?).await?;
            "DOCUMENT_SUBMITTED"
        }
        Command::Correct => {
            let edit: Correction = input(body)?;
            doc.correct_department(
                book,
                &actor.member,
                edit.target,
                conflict,
                edit.department_id,
            )?;
            department(actor, edit.department_id).await?;
            store::round(actor, &latest(&doc)?.review).await?;
            "DOCUMENT_CORRECTED"
        }
        Command::Approve | Command::Reject => {
            let vote: Vote = input(body)?;
            let decision = match (cmd, vote.reason.as_deref()) {
                (Command::Approve, None) => Decision::Approve,
                (Command::Reject, Some(reason))
                    if !reason.contains('\0') && reason.chars().count() <= 4000 =>
                {
                    Decision::Reject(reason)
                }
                _ => return Err(INVALID),
            };
            if let Some(delegation) = vote.delegation_id {
                doc.decide_as_delegate(
                    book,
                    delegation,
                    &actor.member,
                    vote.target,
                    conflict,
                    decision,
                )?;
            } else {
                doc.decide(book, &actor.member, vote.target, conflict, decision)?;
            }
            store::decide(actor, &latest(&doc)?.review).await?;
            if kind == "opening" && doc.status() == DocumentStatus::Approved {
                opening::finalize(actor, &doc).await?;
            }
            if kind == "closing" && doc.status() == DocumentStatus::Approved {
                closing::finalize(actor, &doc).await?;
            }
            if kind == "supplement" && doc.status() == DocumentStatus::Approved {
                receipts::check_supplement(actor, &doc).await?;
            }
            if kind == "expense" && doc.status() == DocumentStatus::Approved {
                expenses::reserve(actor, &doc).await?;
            }
            if kind == "budget" && doc.status() == DocumentStatus::Approved {
                budgets::apply(actor, &doc).await?;
            }
            if doc.matter() == core_approval::Matter::SettingsChange
                && doc.status() == DocumentStatus::Approved
            {
                settings::apply(actor, &doc).await?;
            }
            notifications::outcome(actor, &doc).await?;
            if matches!(decision, Decision::Approve) {
                "STEP_APPROVED"
            } else {
                "STEP_REJECTED"
            }
        }
        Command::Comment => {
            let comment: Comment = input(body)?;
            if !author && !reviewer(&doc, book, &actor.member, conflict) {
                return Err(DENIED);
            }
            if doc.status() != DocumentStatus::InReview
                || latest(&doc)?.review.target != comment.target
            {
                return Err(CONFLICT);
            }
            let text = comment.body.trim();
            if text.is_empty() || text.contains('\0') || text.chars().count() > 4000 {
                return Err(INVALID);
            }
            let comment_id: Uuid = sqlx::query_scalar(
                "INSERT INTO comments(org_id,term_id,version_id,round,body,created_by)
                VALUES($1,$2,$3,$4,$5,$6) RETURNING id",
            )
            .bind(actor.org())
            .bind(actor.term())
            .bind(Uuid::from(comment.target.version))
            .bind(comment.target.round as i32)
            .bind(text)
            .bind(actor.user())
            .fetch_one(&mut *actor.tx)
            .await?;
            let result = json!({"id":comment_id,"target":comment.target});
            audit(actor, "COMMENT_ADDED", "comment", comment_id, None, &result).await?;
            return Ok(result);
        }
        _ => return Err(INTERNAL),
    };
    let result = receipt(&doc, revision);
    audit(actor, action, "document", id.into(), Some(before), &result).await?;
    Ok(result)
}

struct Inspection {
    revision: i64,
    kind: String,
    draft: Draft,
    missing: Vec<&'static str>,
}

async fn inspect(
    actor: &mut Actor,
    id: core_types::DocumentId,
) -> AuthResult<(Timeline, Inspection)> {
    if actor.member.archived || matches!(actor.member.role, Role::Auditor | Role::Admin) {
        return Err(DENIED);
    }
    let (org, term) = (actor.org(), actor.term());
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    let Stored {
        mut doc,
        revision,
        kind,
        ..
    } = store::load(actor, id).await?;
    if doc.author() != actor.member.user_id {
        return Err(DENIED);
    }
    let draft = doc.draft().ok_or(CONFLICT)?.clone();
    validate(actor, &draft).await?;
    let mut missing = Vec::new();
    if draft.title.trim().is_empty() {
        missing.push("title");
    }
    if draft.body.trim().is_empty() {
        missing.push("body");
    }
    if draft.department_id.is_none() {
        missing.push("department_id");
    }
    if missing.is_empty() {
        // Exercise exactly the same checks, without publishing the dry run.
        doc.submit(&state.book, &actor.member, stored(json!(Uuid::now_v7()))?)?;
    }
    Ok((
        state,
        Inspection {
            revision,
            kind,
            draft,
            missing,
        },
    ))
}

pub async fn precheck(mut actor: Actor) -> AuthResult {
    let id = actor.target.document_id.ok_or(INVALID)?;
    let (
        state,
        Inspection {
            revision, missing, ..
        },
    ) = inspect(&mut actor, id).await?;
    state.finish_read(actor).await?;
    Ok(Json(
        json!({"revision":revision,"ready":missing.is_empty(),"missing":missing}),
    ))
}

// Check the saved revision inside the same transaction as AI admission.
// Neither the actor's identity nor draft text comes from the question.
pub(in crate::auth::workspace) async fn review_material(
    actor: &mut Actor,
    id: core_types::DocumentId,
    expected: i64,
) -> AuthResult<Value> {
    let (_, check) = inspect(actor, id).await?;
    if check.revision != expected || !check.missing.is_empty() {
        return Err(CONFLICT);
    }
    let kind = match check.kind.as_str() {
        "plan" => "기획서",
        "letter" => "공문",
        "other" => "기타 서류",
        _ => return Err(DENIED),
    };
    let department: String =
        sqlx::query_scalar("SELECT name FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3")
            .bind(actor.org())
            .bind(actor.term())
            .bind(check.draft.department_id.map(Uuid::from))
            .fetch_one(&mut *actor.tx)
            .await?;
    Ok(json!({"서류":kind,"제목":check.draft.title,"담당 부서":department,"본문":check.draft.body}))
}

// The public reader uses /records. Only this review's participants can open
// the working file. A past vote does not grant access to another department.
fn reviewer(doc: &Document, book: &Delegations, member: &Member, conflict: bool) -> bool {
    let Some(v) = doc.versions().last() else {
        return false;
    };
    if conflict || member.archived || book.active().is_some_and(|d| d.absent == member.user_id) {
        return false;
    }
    member.can_review(
        doc.author(),
        v.author_role,
        Some(v.review.department_id),
        false,
    ) || book.active().is_some_and(|d| {
        doc.matter() == core_approval::Matter::Ordinary
            && d.delegate == member.user_id
            && d.absent != doc.author()
            && d.office != v.author_role
            && member.user_id != doc.author()
    })
}

pub(super) fn summary(item: &Stored, book: &Delegations, member: &Member) -> Option<Value> {
    let doc = &item.doc;
    let author = member.user_id == doc.author();
    let mut data = receipt(doc, item.revision);
    data["kind"] = json!(item.kind);
    if let Some(amount) = item.expense_amount {
        data["expense_amount"] = json!(amount.to_string());
    }
    data["author"] = json!(doc.author());
    data["author_name"] = json!(item.author_name);
    data["department"] = json!(item.department);
    if let Some(draft) = doc.draft() {
        if !author {
            return None;
        }
        data["title"] = json!(draft.title);
        data["department_id"] = json!(draft.department_id);
    } else {
        if !(author || member.can_read_audit() || reviewer(doc, book, member, item.conflict)) {
            return None;
        }
        let v = doc.versions().last()?;
        data["title"] = json!(v.content.title);
        data["requested_at"] = json!(v.review.requested_at);
        data["positions"] = json!(v.review.steps.each_ref().map(|s| s.kind));
        data["submitted_at"] = json!(v.previous_reviews.first().unwrap_or(&v.review).requested_at);
        data["pending_as"] = json!(
            doc.pending_for(book, member, v.review.target, item.conflict)
                .ok()
        );
        if let Some(active) = book.active()
            && doc
                .pending_as_delegate(book, active.id, member, v.review.target, item.conflict)
                .is_ok()
        {
            data["delegation_id"] = json!(active.id);
            data["delegate_for"] = json!(active.office);
        }
    }
    Some(data)
}

pub async fn list(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term) = (actor.org(), actor.term());
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    let documents: Vec<_> = store::history(&mut actor, None)
        .await?
        .iter()
        .filter_map(|item| summary(item, &state.book, &actor.member))
        .collect();
    state.finish_read(actor).await?;
    Ok(Json(json!({"documents":documents})))
}

pub async fn detail(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term, id) = (
        actor.org(),
        actor.term(),
        actor.target.document_id.ok_or(INVALID)?,
    );
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    let item = store::load(&mut actor, id).await?;
    let mut data = summary(&item, &state.book, &actor.member).ok_or(MISSING)?;
    if item.kind == "expense" {
        expenses::describe(&mut actor, &item.doc, &mut data).await?;
    }
    if item.kind == "opening" {
        let version = Uuid::from(latest(&item.doc)?.review.target.version);
        data["opening"] = sqlx::query_scalar(
            "SELECT payload FROM opening_requests WHERE org_id=$1 AND term_id=$2 AND version_id=$3",
        )
        .bind(org)
        .bind(term)
        .bind(version)
        .fetch_one(&mut *actor.tx)
        .await?;
    }
    let doc = &item.doc;
    data["draft"] = json!(doc.draft());
    data["versions"] = json!(doc.versions());
    let all = actor.member.user_id == doc.author() || actor.member.can_read_audit();
    let current = doc.versions().last().map(|v| v.review.target);
    let comments:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('id',c.id,'version',c.version_id,'round',c.round,
            'body',c.body,'author',c.created_by,'author_name',u.name,'created_at',floor(extract(epoch FROM c.created_at))::bigint)
         FROM comments c JOIN document_versions v ON v.id=c.version_id
         JOIN users u ON (u.org_id,u.id)=(c.org_id,c.created_by)
         WHERE c.org_id=$1 AND c.term_id=$2 AND v.document_id=$3
         AND ($4 OR (c.version_id=$5 AND c.round=$6)) ORDER BY c.created_at,c.id")
        .bind(org).bind(term).bind(Uuid::from(id)).bind(all)
        .bind(current.map(|t|Uuid::from(t.version))).bind(current.map(|t|t.round as i32))
        .fetch_all(&mut *actor.tx).await?;
    data["comments"] = json!(comments);
    // Only signatories already visible on this file. No term-wide member directory.
    let signers: Vec<Uuid> = doc
        .versions()
        .iter()
        .flat_map(|v| v.previous_reviews.iter().chain(std::iter::once(&v.review)))
        .flat_map(|r| {
            r.steps
                .iter()
                .filter_map(|s| s.reviewer)
                .chain(r.corrected_by)
        })
        .map(Uuid::from)
        .collect();
    data["names"]=sqlx::query_scalar::<_,Value>(
        "SELECT COALESCE(jsonb_object_agg(id,name),'{}'::jsonb) FROM users WHERE org_id=$1 AND id=ANY($2)")
        .bind(org).bind(signers).fetch_one(&mut *actor.tx).await?;
    state.finish_read(actor).await?;
    Ok(Json(data))
}

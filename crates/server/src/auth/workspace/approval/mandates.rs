use super::*;
use core_approval::{DelegationStatus, ReviewTarget};
use core_types::{DocumentId, UserId};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Appointment {
    Schedule {
        delegate: UserId,
        starts_at: Option<u64>,
        ends_at: u64,
    },
    Propose {
        delegate: UserId,
        absent: UserId,
        document_id: DocumentId,
        target: ReviewTarget,
        ends_at: u64,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

async fn check_conflict(actor: &mut Actor, doc: DocumentId, absent: UserId) -> AuthResult<()> {
    let conflicted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM document_conflicts
        WHERE org_id=$1 AND term_id=$2 AND document_id=$3 AND user_id=$4)",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(Uuid::from(doc))
    .bind(Uuid::from(absent))
    .fetch_one(&mut *actor.tx)
    .await?;
    if conflicted {
        return Err(DENIED);
    }
    Ok(())
}

pub async fn change(
    actor: &mut Actor,
    state: &mut Timeline,
    cmd: Command,
    body: Value,
) -> AuthResult<Value> {
    let id = match cmd {
        Command::Appoint => {
            let id = stored(json!(Uuid::now_v7()))?;
            match input::<Appointment>(body)? {
                Appointment::Schedule {
                    delegate,
                    starts_at,
                    ends_at,
                } => {
                    if ends_at > state.closes_at {
                        return Err(INVALID);
                    }
                    let nominee = state.member(delegate)?;
                    state.book.schedule(
                        id,
                        &actor.member,
                        &nominee,
                        starts_at.unwrap_or(state.book.now()),
                        ends_at,
                    )?;
                }
                Appointment::Propose {
                    delegate,
                    absent,
                    document_id,
                    target,
                    ends_at,
                } => {
                    if ends_at > state.closes_at {
                        return Err(INVALID);
                    }
                    let nominee = state.member(delegate)?;
                    let officer = state.member(absent)?;
                    let item = store::lock(actor, document_id).await?;
                    if item.doc.versions().last().map(|v| v.review.target) != Some(target) {
                        return Err(CONFLICT);
                    }
                    check_conflict(actor, document_id, absent).await?;
                    state.book.propose(
                        id,
                        &actor.member,
                        &officer,
                        &nominee,
                        &item.doc,
                        ends_at,
                    )?;
                }
            }
            id
        }
        Command::Consent => {
            input::<Empty>(body)?;
            let id = actor.target.delegation_id.ok_or(INVALID)?;
            let entry = state.book.get(id).ok_or(MISSING)?;
            if entry.status != DelegationStatus::Collecting {
                return Err(CONFLICT);
            }
            let (doc_id, _) = entry.source.ok_or(INTERNAL)?;
            let item = store::lock(actor, doc_id).await?;
            check_conflict(actor, doc_id, entry.absent).await?;
            state.book.consent(id, &actor.member, &item.doc)?;
            id
        }
        Command::End => {
            input::<Empty>(body)?;
            let id = actor.target.delegation_id.ok_or(INVALID)?;
            state.book.recall(id, &actor.member)?;
            id
        }
        _ => return Err(INTERNAL),
    };
    let entry = state.book.get(id).ok_or(INTERNAL)?;
    Ok(
        json!({"id":id,"status":entry.status,"consent_count":entry.consents.len(),"required_leads":entry.required_leads}),
    )
}

pub async fn list(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term) = (actor.org(), actor.term());
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    let entries:Vec<_>=state.book.entries().iter().map(|e|{
        // No individual ballots or private document data in the shared list.
        json!({"id":e.id,"status":e.status,"absent":e.absent,"office":e.office,"delegate":e.delegate,
           "starts_at":e.starts_at,"ends_at":e.ends_at,"ended_at":e.ended_at,
           "required_leads":e.required_leads,"consent_count":e.consents.len(),
           "consented":e.consents.contains_key(&actor.member.user_id)})
    }).collect();
    let candidates: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',u.id,'name',u.name)
         FROM current_memberships m JOIN users u ON u.id=m.user_id
         WHERE m.org_id=$1 AND m.term_id=$2 AND m.role='TREASURER' ORDER BY u.name,u.id",
    )
    .bind(org)
    .bind(term)
    .fetch_all(&mut *actor.tx)
    .await?;
    let mut sources = Vec::new();
    if !actor.member.archived && actor.member.role != Role::Auditor {
        let conflicts: std::collections::HashSet<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT document_id,user_id FROM document_conflicts WHERE org_id=$1 AND term_id=$2",
        )
        .bind(org)
        .bind(term)
        .fetch_all(&mut *actor.tx)
        .await?
        .into_iter()
        .collect();
        for item in store::history(&mut actor, None).await? {
            let Some(v) = item.doc.versions().last() else {
                continue;
            };
            for officer in state.members.iter().filter(|m| {
                matches!(m.role, Role::President | Role::VicePresident)
                    && m.user_id != actor.member.user_id
            }) {
                if !conflicts.contains(&(item.doc.id().into(), officer.user_id.into()))
                    && state.book.wait_status(&item.doc, officer)
                        == Ok(core_approval::WaitStatus::ConsentAvailable)
                {
                    sources.push(json!({"document_id":item.doc.id(),"target":v.review.target,"absent":officer.user_id,
                        "office":officer.role,"title":v.content.title,"requested_at":v.review.requested_at}));
                }
            }
        }
    }
    let result = json!({"delegations":entries,"now":state.book.now(),"term_end":state.closes_at,
        "candidates":candidates,"eligible_requests":sources});
    state.finish_read(actor).await?;
    Ok(Json(result))
}

//! Monetary values cross the WebView as decimal strings, including journal reversals.
use super::*;
use core_approval::{Document, Draft};
use core_types::{DocumentId, DocumentVersionId, Money};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    semester: i16,
    revision: i32,
    reason: String,
    lines: Vec<Change>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    department_id: Uuid,
    name: String,
    amount: Value,
}

#[derive(sqlx::FromRow)]
struct Position {
    id: Uuid,
    department_id: Uuid,
    department: String,
    name: String,
    allocated: i64,
    spent: i64,
    reserved: i64,
}

impl Position {
    fn wire(&self) -> Value {
        json!({"id":self.id,"department_id":self.department_id,"department":self.department,"name":self.name,
            "allocated":self.allocated.to_string(),"spent":self.spent.to_string(),"reserved":self.reserved.to_string(),
            "remaining":(i128::from(self.allocated)-i128::from(self.spent)-i128::from(self.reserved)).to_string()})
    }
}

struct Scope {
    department: Option<Uuid>,
    can_propose: bool,
}

async fn scope(actor: &mut Actor) -> AuthResult<Scope> {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let mut department = None;
    let mut author = actor.member.role == Role::Treasurer;
    if actor.member.role == Role::DeptLead {
        let id = Uuid::from(actor.member.department_id.ok_or(DENIED)?);
        author = sqlx::query_scalar(
            "SELECT name='기획부' FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3",
        )
        .bind(actor.org())
        .bind(actor.term())
        .bind(id)
        .fetch_one(&mut *actor.tx)
        .await?;
        if !author {
            department = Some(id);
        }
    }
    Ok(Scope {
        department,
        can_propose: author && !actor.member.archived,
    })
}

async fn departments(actor: &mut Actor) -> AuthResult<Vec<(Uuid, String)>> {
    Ok(sqlx::query_as(
        "SELECT id,name FROM departments WHERE org_id=$1 AND term_id=$2 ORDER BY name,id",
    )
    .bind(actor.org())
    .bind(actor.term())
    .fetch_all(&mut *actor.tx)
    .await?)
}

async fn status(actor: &mut Actor, semester: i16) -> AuthResult<(i32, bool)> {
    Ok(sqlx::query_as("SELECT coalesce((SELECT max(revision) FROM budgets WHERE org_id=$1 AND term_id=$2 AND semester=$3),0),
        EXISTS(SELECT FROM budget_proposals p WHERE org_id=$1 AND term_id=$2 AND semester=$3
        AND EXISTS(SELECT FROM approval_steps WHERE version_id=p.version_id AND decision='Pending')
        AND NOT EXISTS(SELECT FROM approval_steps WHERE version_id=p.version_id AND decision='Rejected'))")
        .bind(actor.org()).bind(actor.term()).bind(semester).fetch_one(&mut *actor.tx).await?)
}

async fn positions(
    actor: &mut Actor,
    semester: i16,
    department: Option<Uuid>,
) -> AuthResult<Vec<Position>> {
    Ok(sqlx::query_as("SELECT p.id,p.department_id,d.name AS department,p.name,p.allocated,p.spent,p.reserved
        FROM budget_positions p JOIN departments d ON d.id=p.department_id
        WHERE p.org_id=$1 AND p.term_id=$2 AND p.semester=$3 AND ($4::uuid IS NULL OR p.department_id=$4)
        ORDER BY d.name,d.id,p.name,p.id")
        .bind(actor.org()).bind(actor.term()).bind(semester).bind(department).fetch_all(&mut *actor.tx).await?)
}

pub(in crate::auth::workspace) async fn ai_budget(
    a: &mut Actor,
    id: core_types::BudgetLineId,
) -> AuthResult<ai::amounts::Sheet> {
    use ai::amounts::{Figure, Sheet, Source};
    let access = scope(a).await?;
    let (semester,dept,name,allocated,spent,reserved):(i16,String,String,i64,i64,i64)=sqlx::query_as(
        "SELECT p.semester,d.name,p.name,p.allocated,p.spent,p.reserved
         FROM budget_positions p JOIN departments d ON d.id=p.department_id
         WHERE p.org_id=$1 AND p.term_id=$2 AND p.id=$3 AND ($4::uuid IS NULL OR p.department_id=$4)")
        .bind(a.org()).bind(a.term()).bind(Uuid::from(id)).bind(access.department)
        .fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
    let (allocated, spent, reserved) = (
        i128::from(allocated),
        i128::from(spent),
        i128::from(reserved),
    );
    Ok(Sheet {
        source: Source::Budget { id },
        label: format!("{semester}학기 {dept} · {name}"),
        figures: vec![
            Figure::new("예산액", allocated),
            Figure::new("집행액", spent),
            Figure::new("예약액", reserved),
            Figure::new("잔액", allocated - spent - reserved),
        ],
    })
}

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    let term = actor.term();
    Timeline::lock(&mut actor.tx, term).await?;
    let access = scope(&mut actor).await?;
    let mut periods = Vec::new();
    for semester in 1..=2 {
        let (revision, pending) = status(&mut actor, semester).await?;
        let rows = positions(&mut actor, semester, access.department).await?;
        let (mut allocated, mut spent, mut reserved) = (0_i128, 0_i128, 0_i128);
        for row in &rows {
            allocated += i128::from(row.allocated);
            spent += i128::from(row.spent);
            reserved += i128::from(row.reserved);
        }
        periods.push(json!({"semester":semester,"revision":revision,"pending":pending,
            "allocated":allocated.to_string(),"spent":spent.to_string(),"reserved":reserved.to_string(),
            "remaining":(allocated-spent-reserved).to_string(),
            "lines":rows.iter().map(Position::wire).collect::<Vec<_>>()}));
    }
    let choices: Vec<Value> = if access.can_propose {
        departments(&mut actor)
            .await?
            .into_iter()
            .map(|(id, name)| json!({"id":id,"name":name}))
            .collect()
    } else {
        vec![]
    };
    let semester:i32=sqlx::query_scalar("SELECT CASE WHEN extract(month FROM now() AT TIME ZONE 'Asia/Seoul') BETWEEN 3 AND 8 THEN 1 ELSE 2 END")
        .fetch_one(&mut *actor.tx).await?;
    actor.tx.commit().await?;
    Ok(Json(
        json!({"semester":semester,"periods":periods,"own_only":access.department.is_some(),
        "departments":choices,"can_propose":access.can_propose,
        "can_view_evidence":matches!(actor.member.role,Role::President|Role::VicePresident|Role::Treasurer|Role::Auditor)}),
    ))
}

pub(super) async fn detail(mut actor: Actor) -> AuthResult {
    let id = Uuid::from(actor.target.budget_line_id.ok_or(INVALID)?);
    let term = actor.term();
    Timeline::lock(&mut actor.tx, term).await?;
    let access = scope(&mut actor).await?;
    let semester: i16 = sqlx::query_scalar(
        "SELECT semester FROM budget_positions WHERE org_id=$1 AND term_id=$2
        AND id=$3 AND ($4::uuid IS NULL OR department_id=$4)",
    )
    .bind(actor.org())
    .bind(term)
    .bind(id)
    .bind(access.department)
    .fetch_optional(&mut *actor.tx)
    .await?
    .ok_or(MISSING)?;
    let entries:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('date',e.entry_date,'description',e.description,'seq',e.seq::text,
             'reversal',e.reverses_entry_id IS NOT NULL,'amount',sum(j.debit-j.credit)::text)
         FROM journal_entries e JOIN journal_lines j ON j.entry_id=e.id
         WHERE e.org_id=$1 AND j.budget_line_id=$2 GROUP BY e.id ORDER BY e.entry_date DESC,e.seq DESC")
        .bind(actor.org()).bind(id).fetch_all(&mut *actor.tx).await?;
    let holds:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('date',x.planned_on,'description',v.title,'amount',h.amount::text)
         FROM effective_reservations h JOIN expense_requests x ON h.expense_id=x.id
         JOIN document_versions v ON v.id=x.version_id
         WHERE h.org_id=$1 AND h.line_id=$2 AND h.cancelled_at IS NULL
           AND NOT EXISTS (SELECT FROM journal_entries e WHERE e.org_id=h.org_id AND e.expense_id=h.expense_id
             AND e.reverses_entry_id IS NULL)
         ORDER BY x.planned_on,v.id")
        .bind(actor.org()).bind(id).fetch_all(&mut *actor.tx).await?;
    actor.tx.commit().await?;
    Ok(Json(
        json!({"id":id,"semester":semester,"entries":entries,"holds":holds}),
    ))
}

struct Adjustment {
    id: Uuid,
    previous: i64,
    proposed: i64,
}

async fn prepare(actor: &mut Actor, request: &Proposal) -> AuthResult<(Draft, Vec<Adjustment>)> {
    let reason = nonempty(&request.reason, 500)?;
    if !matches!(request.semester, 1 | 2)
        || !(1..=100).contains(&request.lines.len())
        || request.revision < 0
    {
        return Err(INVALID);
    }
    let (revision, pending) = status(actor, request.semester).await?;
    if pending || revision != request.revision {
        return Err(CONFLICT);
    }
    let choices = departments(actor).await?;
    let current = positions(actor, request.semester, None).await?;
    let before: i128 = current.iter().map(|p| i128::from(p.allocated)).sum();
    let mut after = before;
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    let mut items = String::new();
    for line in &request.lines {
        let name = nonempty(&line.name, 60)?;
        let (dept, label) = choices
            .iter()
            .find(|(id, _)| *id == line.department_id)
            .ok_or(INVALID)?;
        if !seen.insert((dept, name)) {
            return Err(INVALID);
        }
        let amount = match &line.amount {
            Value::String(s) => s.parse::<Money>(),
            n => Money::new(n.as_i64().ok_or(INVALID)?),
        }
        .map_err(|_| INVALID)?;
        let position = current
            .iter()
            .find(|p| p.department_id == *dept && p.name == name);
        let previous = position.map_or(0, |p| p.allocated);
        if previous == amount.won() {
            return Err(INVALID);
        }
        let id = if let Some(row) = position {
            if i128::from(amount.won()) < i128::from(row.spent) + i128::from(row.reserved) {
                return Err(CONFLICT);
            }
            row.id
        } else {
            sqlx::query_scalar("WITH added AS (
                INSERT INTO budget_lines(org_id,term_id,semester,department_id,name) VALUES ($1,$2,$3,$4,$5)
                ON CONFLICT (org_id,term_id,semester,department_id,name) DO NOTHING RETURNING id)
                SELECT id FROM added UNION ALL SELECT id FROM budget_lines
                WHERE org_id=$1 AND term_id=$2 AND semester=$3 AND department_id=$4 AND name=$5")
                .bind(actor.org()).bind(actor.term()).bind(request.semester).bind(dept).bind(name)
                .fetch_one(&mut *actor.tx).await?
        };
        after += i128::from(amount.won()) - i128::from(previous);
        items.push_str(&format!(
            "    [{label}] {name}　{} → {amount}\n",
            Money::new(previous).map_err(|_| INTERNAL)?
        ));
        changes.push(Adjustment {
            id,
            previous,
            proposed: amount.won(),
        });
    }
    let total = |n| Money::new(i64::try_from(n).map_err(|_| INVALID)?).map_err(|_| INVALID);
    let action = if revision == 0 { "편성" } else { "변경" };
    let draft = Draft {
        title: format!(
            "{}학기 예산 {action}안 · {}차",
            request.semester,
            i64::from(revision) + 1
        ),
        body: format!(
            "**총예산**　{} → {}\n\n**항목별 배정액**\n\n{items}\n**{action} 사유**\n\n    {reason}",
            total(before)?,
            total(after)?
        ),
        department_id: actor.member.department_id,
        files: vec![],
    };
    if draft.body.chars().count() > 20000 {
        return Err(INVALID);
    }
    Ok((draft, changes))
}

pub(super) async fn propose(
    actor: &mut Actor,
    book: &Delegations,
    body: Value,
) -> AuthResult<Value> {
    if !scope(actor).await?.can_propose {
        return Err(DENIED);
    }
    let request: Proposal = input(body)?;
    let (draft, changes) = prepare(actor, &request).await?;
    let id = DocumentId::generate();
    let mut doc = Document::new(id, &actor.member, draft)?;
    let target = doc.submit(book, &actor.member, DocumentVersionId::generate())?;
    let (org, term, version) = (actor.org(), actor.term(), Uuid::from(target.version));
    sqlx::query(
        "INSERT INTO documents(id,org_id,term_id,created_by,kind,matter)
        VALUES ($1,$2,$3,$4,'budget','Ordinary')",
    )
    .bind(Uuid::from(id))
    .bind(org)
    .bind(term)
    .bind(actor.user())
    .execute(&mut *actor.tx)
    .await?;
    store::submit(actor, id, doc.versions().last().ok_or(INTERNAL)?).await?;
    sqlx::query("INSERT INTO budget_proposals(version_id,org_id,term_id,semester,base_revision,reason) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(version).bind(org).bind(term).bind(request.semester).bind(request.revision)
        .bind(request.reason.trim()).execute(&mut *actor.tx).await?;
    for row in changes {
        sqlx::query("INSERT INTO budget_changes(org_id,term_id,semester,version_id,line_id,previous,proposed)
            VALUES ($1,$2,$3,$4,$5,$6,$7)")
            .bind(org).bind(term).bind(request.semester).bind(version).bind(row.id).bind(row.previous).bind(row.proposed)
            .execute(&mut *actor.tx).await?;
    }
    audit(actor,"BUDGET_PROPOSED","document",id.into(),None,
        &json!({"target":target,"semester":request.semester,"base_revision":request.revision,"count":request.lines.len()})).await?;
    Ok(documents::receipt(&doc, 1))
}

pub(super) async fn apply(actor: &mut Actor, doc: &Document) -> AuthResult<()> {
    let target = doc.versions().last().ok_or(INTERNAL)?.review.target;
    let (semester, revision): (i16, i32) = sqlx::query_as(
        "INSERT INTO budgets(org_id,term_id,semester,revision,version_id)
         SELECT org_id,term_id,semester,base_revision+1,version_id FROM budget_proposals
         WHERE org_id=$1 AND term_id=$2 AND version_id=$3 RETURNING semester,revision",
    )
    .bind(actor.org())
    .bind(actor.term())
    .bind(Uuid::from(target.version))
    .fetch_one(&mut *actor.tx)
    .await
    .map_err(|e| match e.as_database_error() {
        Some(db) if db.is_check_violation() || db.is_unique_violation() => CONFLICT,
        _ => HttpError::from(e),
    })?;
    audit(
        actor,
        "BUDGET_APPLIED",
        "document",
        doc.id().into(),
        Some(json!({"semester":semester,"revision":revision-1})),
        &json!({"semester":semester,"revision":revision,"target":target}),
    )
    .await
}

//! Expense submissions use the normal document timeline, but only the server
//! composes the immutable cost breakdown and selects the reservation amount.
use super::super::rules;
use super::*;
use core_accounting::expense::{ExpenseItem, Payment, expense_total, planned_date};
use core_approval::{Document, Draft, ReviewTarget};
use core_types::{BudgetLineId, DepartmentId, DocumentId, DocumentVersionId, ErrorCode, Money};
use data_encoding::BASE64;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    title: String,
    department_id: DepartmentId,
    purpose: String,
    planned_on: String,
    budget_line_id: BudgetLineId,
    items: Vec<ExpenseItem>,
    #[serde(deserialize_with = "core_accounting::expense::decimal")]
    total: String,
    payment: Payment,
    disclosure: String,
    quote: Option<Quote>,
    revises: Option<Revision>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    document_id: DocumentId,
    target: ReviewTarget,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Quote {
    name: String,
    data: String,
}

impl Quote {
    pub(super) fn decode(self) -> AuthResult<(String, Vec<u8>)> {
        let name = nonempty(&self.name, 160)?;
        if name.contains(['/', '\\', ':']) {
            return Err(INVALID);
        }
        let bytes = BASE64.decode(self.data.as_bytes()).map_err(|_| INVALID)?;
        let extension = name.rsplit_once('.').ok_or(INVALID)?.1.to_ascii_lowercase();
        let valid = match extension.as_str() {
            "pdf" => bytes.starts_with(b"%PDF-"),
            "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "jpg" | "jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
            _ => false,
        };
        if !valid || bytes.len() > 100 * 1024 * 1024 {
            return Err(INVALID);
        }
        Ok((name.into(), bytes))
    }
}

pub(super) async fn list(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term, user) = (actor.org(), actor.term(), actor.user());
    Timeline::lock(&mut actor.tx, term).await?;
    let dept = actor.member.department_id.map(Uuid::from);
    let can_submit = !actor.member.archived
        && matches!(actor.member.role, Role::DeptLead | Role::Treasurer)
        && dept.is_some();
    let department: Option<String> =
        sqlx::query_scalar("SELECT name FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3")
            .bind(org)
            .bind(term)
            .bind(dept)
            .fetch_optional(&mut *actor.tx)
            .await?;
    // Even a planner with a council-wide budget view submits only for their own department.
    let lines: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'name',name,'semester',semester,
        'remaining',(allocated-spent-reserved)::text) FROM budget_positions
        WHERE org_id=$1 AND term_id=$2 AND department_id=$3 AND $4 ORDER BY semester,name,id",
    )
    .bind(org)
    .bind(term)
    .bind(dept)
    .bind(can_submit)
    .fetch_all(&mut *actor.tx)
    .await?;
    let own = if actor.member.role == Role::DeptLead {
        Some(dept.ok_or(DENIED)?)
    } else {
        None
    };
    let requests:Vec<Value>=sqlx::query_scalar(
        "SELECT jsonb_build_object('id',x.id,'document_id',v.document_id,'version',v.id,'number',v.number,
            'title',v.title,'department',d.name,'line',p.name,'semester',p.semester,'amount',x.amount::text,
            'planned_on',x.planned_on,'payment',x.payment,'mine',v.created_by=$4,
            'status',CASE WHEN 'Rejected' IN (a.decision,b.decision) THEN 'Rejected'
                          WHEN h.expense_id IS NOT NULL THEN 'Approved' ELSE 'InReview' END,
            'revision_data', CASE WHEN v.created_by=$4 AND 'Rejected' IN (a.decision,b.decision)
                THEN jsonb_build_object('purpose',x.purpose,'disclosure',x.disclosure,'items',x.items,
                'budget_line_id',x.line_id,'reason',coalesce(a.reason,b.reason),'quote_name',x.quote_name) END)
        FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
        JOIN departments d ON d.id=x.department_id JOIN budget_lines p ON p.id=x.line_id
        JOIN approval_steps a ON a.version_id=v.id AND a.round=1 AND a.position=1
        JOIN approval_steps b ON b.version_id=v.id AND b.round=1 AND b.position=2
        LEFT JOIN budget_reservations h ON h.expense_id=x.id
        WHERE x.org_id=$1 AND x.term_id=$2 AND ($3::uuid IS NULL OR x.department_id=$3)
          AND NOT EXISTS(SELECT FROM document_versions n WHERE n.document_id=v.document_id AND n.number>v.number)
        ORDER BY v.id DESC")
        .bind(org).bind(term).bind(own).bind(user).fetch_all(&mut *actor.tx).await?;
    let cfg = rules::settings(&mut actor).await?;
    actor.tx.commit().await?;
    Ok(Json(
        json!({"department_id":dept,"department":department,"can_submit":can_submit,"lines":lines,"requests":requests,"joint_won":cfg["joint_won"]}),
    ))
}

pub(super) async fn describe(
    actor: &mut Actor,
    doc: &Document,
    data: &mut Value,
) -> AuthResult<()> {
    let version = doc.versions().last().ok_or(INTERNAL)?.review.target.version;
    data["expense"]=sqlx::query_scalar::<_,Value>(
        "SELECT jsonb_build_object('id',x.id,'name',p.name,'semester',p.semester,'amount',x.amount::text,
             'remaining',(p.allocated-p.spent-p.reserved)::text,
             'after',(p.allocated-p.spent-p.reserved-x.amount)::text,
             'held',EXISTS(SELECT FROM budget_reservations WHERE expense_id=x.id))
         FROM expense_requests x JOIN budget_positions p ON p.id=x.line_id WHERE x.version_id=$1")
        .bind(Uuid::from(version)).fetch_one(&mut *actor.tx).await?;
    data["quotes"]=sqlx::query_scalar::<_,Value>(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('version',v.id,'number',v.number,'name',x.quote_name)
          ORDER BY v.number DESC),'[]'::jsonb)
         FROM document_versions v JOIN expense_requests x ON x.version_id=v.id
         WHERE v.document_id=$1 AND x.quote_name IS NOT NULL")
        .bind(Uuid::from(doc.id())).fetch_one(&mut *actor.tx).await?;
    Ok(())
}

pub(super) async fn quote(mut actor: Actor) -> AuthResult {
    if !actor.member.can_read_records() {
        return Err(DENIED);
    }
    let id = actor.target.document_id.ok_or(INVALID)?;
    let version = actor.target.quote_version.ok_or(INVALID)?;
    let (org, term) = (actor.org(), actor.term());
    let state = Timeline::load(&mut actor.tx, org, term).await?;
    let item = store::load(&mut actor, id).await?;
    documents::summary(&item, &state.book, &actor.member).ok_or(MISSING)?;
    let (name,bytes):(String,Vec<u8>)=sqlx::query_as(
        "SELECT x.quote_name,x.quote_bytes FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
         WHERE v.document_id=$1 AND v.id=$2 AND x.org_id=$3 AND x.term_id=$4 AND x.quote_name IS NOT NULL")
        .bind(Uuid::from(id)).bind(Uuid::from(version)).bind(org).bind(term)
        .fetch_optional(&mut *actor.tx).await?.ok_or(MISSING)?;
    state.finish_read(actor).await?;
    Ok(Json(
        json!({"id":id,"version":version,"name":name,"data":BASE64.encode(&bytes)}),
    ))
}

pub(super) fn sufficient(remaining: i64, requested: Money) -> AuthResult<()> {
    let remaining = Money::new(remaining).map_err(|_| INTERNAL)?;
    if requested > remaining {
        return Err(HttpError(ErrorCode::BudgetExceeded {
            remaining,
            requested,
        }));
    }
    Ok(())
}

fn draft(
    r: &Request,
    semester: i16,
    line: &str,
    amount: Money,
    threshold: i64,
    attachment: Option<&str>,
) -> AuthResult<Draft> {
    let title = nonempty(&r.title, 200)?;
    let purpose = nonempty(&r.purpose, 500)?;
    let disclosure = nonempty(&r.disclosure, 300)?;
    let mut body = format!(
        "**지출 예정액**　{amount}\n\n**예산 항목**　{semester}학기\n\n    {line}\n\n**사용 예정일**　{}\n\n**지급 방식**　{}\n\n**사용 목적**\n\n    {purpose}\n\n**품목별 내역**\n\n",
        r.planned_on,
        r.payment.label()
    );
    for (i, row) in r.items.iter().enumerate() {
        let price = row.unit_price.parse::<Money>().map_err(|_| INVALID)?;
        let cost = row.amount().map_err(|_| INVALID)?;
        body.push_str(&format!(
            "    {}. {} · {} × {} = {cost} · {}\n",
            i + 1,
            row.name,
            price,
            row.quantity,
            row.vendor
        ));
    }
    body.push_str(&format!(
        "\n**이해관계 신고**\n\n    {disclosure}\n\n**견적서**\n\n    {}",
        attachment.unwrap_or("미첨부")
    ));
    if amount.won() >= threshold {
        body += "\n\n세칙 제11조에 따라 공동 과제로 등록할 대상입니다.";
    }
    if body.chars().count() > 20000 {
        return Err(INVALID);
    }
    Ok(Draft {
        title: title.into(),
        body,
        department_id: Some(r.department_id),
        files: vec![],
    })
}

pub(super) async fn submit(
    actor: &mut Actor,
    book: &Delegations,
    body: Value,
) -> AuthResult<Value> {
    if !matches!(actor.member.role, Role::DeptLead | Role::Treasurer) {
        return Err(DENIED);
    }
    let mut r: Request = input(body)?;
    if actor.member.department_id != Some(r.department_id) {
        return Err(DENIED);
    }
    planned_date(&r.planned_on).ok_or(INVALID)?;
    let amount = expense_total(&r.items).map_err(|_| INVALID)?;
    if r.total.parse::<Money>().map_err(|_| INVALID)? != amount {
        return Err(INVALID);
    }
    for row in &mut r.items {
        row.unit_price = row
            .unit_price
            .parse::<Money>()
            .map_err(|_| INVALID)?
            .won()
            .to_string();
        row.name = row.name.trim().into();
        row.vendor = row.vendor.trim().into();
    }
    let (org, term, dept, line) = (
        actor.org(),
        actor.term(),
        Uuid::from(r.department_id),
        Uuid::from(r.budget_line_id),
    );
    let (semester, name, remaining): (i16, String, i64) = sqlx::query_as(
        "SELECT semester,name,allocated-spent-reserved FROM budget_positions
         WHERE org_id=$1 AND term_id=$2 AND department_id=$3 AND id=$4",
    )
    .bind(org)
    .bind(term)
    .bind(dept)
    .bind(line)
    .fetch_optional(&mut *actor.tx)
    .await?
    .ok_or(MISSING)?;
    sufficient(remaining, amount)?;
    let quote = r.quote.take().map(Quote::decode).transpose()?;
    let draft = draft(
        &r,
        semester,
        &name,
        amount,
        rules::settings(actor).await?["joint_won"]
            .as_i64()
            .unwrap_or(500000),
        quote.as_ref().map(|q| q.0.as_str()),
    )?;
    let (mut doc, mut revision) = if let Some(previous) = &r.revises {
        let old = store::lock(actor, previous.document_id).await?;
        if old.kind != "expense" || old.doc.author() != actor.member.user_id {
            return Err(DENIED);
        }
        let mut doc = old.doc;
        doc.revise(&actor.member, previous.target)?;
        doc.edit(&actor.member, draft)?;
        (doc, old.revision)
    } else {
        let id = DocumentId::generate();
        let doc = Document::new(id, &actor.member, draft)?;
        sqlx::query("INSERT INTO documents(id,org_id,term_id,created_by,kind) VALUES($1,$2,$3,$4,'expense')")
            .bind(Uuid::from(id)).bind(org).bind(term).bind(actor.user()).execute(&mut *actor.tx).await?;
        (doc, 1)
    };
    let target = doc.submit(book, &actor.member, DocumentVersionId::generate())?;
    if r.revises.is_some() {
        revision = store::update_draft(actor, &doc, revision).await?;
    }
    store::submit(actor, doc.id(), doc.versions().last().ok_or(INTERNAL)?).await?;
    let expense:Uuid=sqlx::query_scalar(
        "INSERT INTO expense_requests(org_id,term_id,department_id,version_id,line_id,purpose,planned_on,payment,disclosure,items,amount,quote_name,quote_bytes)
         VALUES($1,$2,$3,$4,$5,$6,$7::text::date,$8,$9,$10,$11,$12,$13) RETURNING id")
        .bind(org).bind(term).bind(dept).bind(Uuid::from(target.version)).bind(line).bind(r.purpose.trim())
        .bind(r.planned_on).bind(json!(r.payment).as_str().ok_or(INTERNAL)?).bind(r.disclosure.trim())
        .bind(json!(r.items)).bind(amount.won()).bind(quote.as_ref().map(|q|&q.0)).bind(quote.as_ref().map(|q|&q.1))
        .fetch_one(&mut *actor.tx).await.map_err(conflict)?;
    let mut receipt = documents::receipt(&doc, revision);
    receipt["expense_id"] = json!(expense);
    audit(
        actor,
        "EXPENSE_SUBMITTED",
        "expense",
        expense,
        None,
        &json!({"document":doc.id(),"target":target,"line":line,"amount":amount.won()}),
    )
    .await?;
    Ok(receipt)
}

pub(super) fn conflict(e: sqlx::Error) -> HttpError {
    match e.as_database_error() {
        Some(db) if db.is_check_violation() || db.is_unique_violation() => CONFLICT,
        _ => HttpError::from(e),
    }
}

pub(super) async fn reserve(actor: &mut Actor, doc: &Document) -> AuthResult<()> {
    let target = doc.versions().last().ok_or(INTERNAL)?.review.target;
    let (org, term) = (actor.org(), actor.term());
    let (expense,line,amount):(Uuid,Uuid,i64)=sqlx::query_as(
        "SELECT x.id,x.line_id,x.amount FROM expense_requests x JOIN budget_lines l ON l.id=x.line_id
         WHERE x.org_id=$1 AND x.term_id=$2 AND x.version_id=$3 FOR NO KEY UPDATE OF l")
        .bind(org).bind(term).bind(Uuid::from(target.version)).fetch_one(&mut *actor.tx).await?;
    let remaining: i64 =
        sqlx::query_scalar("SELECT allocated-spent-reserved FROM budget_positions WHERE id=$1")
            .bind(line)
            .fetch_one(&mut *actor.tx)
            .await?;
    sufficient(remaining, Money::new(amount).map_err(|_| INTERNAL)?)?;
    sqlx::query(
        "INSERT INTO budget_reservations(org_id,expense_id,line_id,amount) VALUES($1,$2,$3,$4)",
    )
    .bind(org)
    .bind(expense)
    .bind(line)
    .bind(amount)
    .execute(&mut *actor.tx)
    .await
    .map_err(conflict)?;
    audit(
        actor,
        "EXPENSE_RESERVED",
        "expense",
        expense,
        Some(json!({"remaining":remaining})),
        &json!({"line":line,"amount":amount,"remaining":remaining-amount,"target":target}),
    )
    .await
}

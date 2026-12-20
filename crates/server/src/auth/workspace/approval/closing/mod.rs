//! Closing is an immutable joint approval. Recompute the snapshot under the
//! same locks that serialize postings, bank revisions and approval votes.
mod archive;
mod output;
mod settlement;
use super::*;
use axum::response::{IntoResponse, Response};
use core_accounting::{JournalRecord, expense::planned_date};
use core_approval::{Document, Draft};
use core_types::{DocumentId, DocumentVersionId};
use data_encoding::HEXLOWER;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use settlement::Report;
use time::Date;

fn hash(data: &[u8]) -> String {
    HEXLOWER.encode(digest(&SHA256, data).as_ref())
}
fn parse_month(month: &str) -> AuthResult<Date> {
    planned_date(&format!("{month}-01")).ok_or(INVALID)
}
fn last_day(d: Date) -> AuthResult<Date> {
    d.replace_day(d.month().length(d.year()))
        .map_err(|_| INVALID)
}
fn allowed(a: &Actor) -> AuthResult<()> {
    if !a.member.can_read_records() {
        return Err(DENIED);
    }
    Ok(())
}
fn holder(a: &Actor) -> bool {
    matches!(
        a.member.role,
        Role::President | Role::VicePresident | Role::Treasurer
    )
}
async fn limits(a: &mut Actor) -> AuthResult<(Date, Date, Date)> {
    Ok(sqlx::query_as("SELECT least(t.starts_on,s.starts_on),t.ends_on,(clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date
        FROM terms t LEFT JOIN ledger_starts s ON s.term_id=t.id AND s.last_seq>0 WHERE t.id=$1 AND t.org_id=$2")
        .bind(a.term()).bind(a.org()).fetch_one(&mut *a.tx).await?)
}

async fn snapshot(
    a: &mut Actor,
    start: Date,
    rows: &[JournalRecord],
    report: &Report,
) -> AuthResult<Value> {
    let end = last_day(start)?;
    let (org, term) = (a.org(), a.term());
    let bank:Option<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'revision',revision,
            'difference',difference::text,'balance',closing_balance::text,'pending',pending+unpaired,
            'ready',difference=0 AND pending=0 AND unpaired=0)
        FROM bank_results WHERE org_id=$1 AND term_id=$2 AND month_start=$3")
        .bind(org).bind(term).bind(start).fetch_optional(&mut *a.tx).await?;
    let (pending, advances): (i64, Vec<Uuid>) = sqlx::query_as(
        "SELECT count(*) FILTER(WHERE kind<>'advance'),
        coalesce(array_agg(id ORDER BY id) FILTER(WHERE kind='advance'),ARRAY[]::uuid[])
        FROM closing_obligations WHERE org_id=$1 AND day BETWEEN $2 AND $3",
    )
    .bind(org)
    .bind(start)
    .bind(end)
    .fetch_one(&mut *a.tx)
    .await?;
    let (seq, head, first) = match ledger::check(a, rows).await? {
        Ok((head, _)) => (head.seq, HEXLOWER.encode(&head.hash), None),
        Err(seq) => (0, String::new(), Some(seq.to_string())),
    };
    Ok(
        json!({"month":&start.to_string()[..7],"head":head,"seq":seq.to_string(),"first":first,
        "bank":bank,"pending":pending,"advances":advances,"income":report.income,"expense":report.expense,
        "receipts":report.receipts.len(),"losses":report.losses(),
        "report_hash":hash(&serde_json::to_vec(report).map_err(|_|INTERNAL)?)}),
    )
}
fn ready(s: &Value, reason: Option<&str>) -> bool {
    s["pending"] == 0
        && s["first"].is_null()
        && s["bank"]["ready"] == true
        && s["advances"]
            .as_array()
            .is_some_and(|v| v.is_empty() == reason.is_none())
}
async fn pending(a: &mut Actor, start: Date) -> AuthResult<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT e.document_id FROM closing_requests p JOIN evidence_decisions e ON e.id=p.version_id
        WHERE p.org_id=$1 AND p.term_id=$2 AND p.month_start=$3 AND e.status='Pending' LIMIT 1")
        .bind(a.org()).bind(a.term()).bind(start).fetch_optional(&mut *a.tx).await?)
}
async fn closed(a: &mut Actor, start: Date) -> AuthResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM period_closings WHERE org_id=$1 AND month_start=$2)",
    )
    .bind(a.org())
    .bind(start)
    .fetch_one(&mut *a.tx)
    .await?)
}
pub(super) async fn list(mut a: Actor) -> AuthResult {
    allowed(&a)?;
    let (org, term) = (a.org(), a.term());
    let state = Timeline::load(&mut a.tx, org, term).await?;
    let (begin, end, today) = limits(&mut a).await?;
    let last = end.min(today);
    let month = a
        .filters
        .month
        .as_deref()
        .map(parse_month)
        .transpose()?
        .unwrap_or(last.replace_day(1).map_err(|_| INVALID)?);
    if month > last || last_day(month)? < begin {
        return Err(INVALID);
    }
    let rows = ledger::locked(&mut a).await?;
    let report = Report::load(&mut a, month, last_day(month)?).await?;
    let mut checks = snapshot(&mut a, month, &rows, &report).await?;
    let count = checks["advances"].as_array().ok_or(INTERNAL)?.len();
    checks["advances"] = json!(count);
    let request = pending(&mut a, month).await?;
    let sealed = closed(&mut a, month).await?;
    let history:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',v.document_id,'month',to_char(c.month_start,'YYYY-MM'),
        'seq',c.seal_seq::text,'hash',encode(c.seal_hash,'hex'),'created',to_char(c.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
        'size',octet_length(z.payload),'digest',encode(z.digest,'hex'))
        FROM period_closings c JOIN document_versions v ON v.id=c.approval_version
        JOIN closing_archives z ON z.version_id=c.approval_version
        WHERE c.org_id=$1 AND v.term_id=$2 ORDER BY c.month_start DESC")
        .bind(org).bind(term).fetch_all(&mut *a.tx).await?;
    let can_request = state.book.can_post_ledger(&a.member, false);
    // Term-scoped entries may predate the first day in office, e.g. receipts
    // registered after handover. Include them in the first month's preview.
    let begin = begin.replace_day(1).map_err(|_| INVALID)?;
    let data = json!({"checks":checks,"can_request":can_request,"can_download":holder(&a),
        "closed":sealed,"pending":request,"history":history,"start":begin.to_string(),"end":last.to_string()});
    state.finish_read(a).await?;
    Ok(Json(data))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestMonth {
    month: String,
    reason: Option<String>,
}
pub(super) async fn propose(a: &mut Actor, book: &Delegations, body: Value) -> AuthResult<Value> {
    if !book.can_post_ledger(&a.member, false) {
        return Err(DENIED);
    }
    let request: RequestMonth = input(body)?;
    let reason = request
        .reason
        .as_deref()
        .map(|s| nonempty(s, 500))
        .transpose()?;
    let start = parse_month(&request.month)?;
    let end = last_day(start)?;
    opening::require_started(a, end).await?;
    let (begin, finish, today) = limits(a).await?;
    if start > finish.min(today) || end < begin {
        return Err(INVALID);
    }
    let rows = ledger::locked(a).await?;
    if closed(a, start).await? || pending(a, start).await?.is_some() {
        return Err(CONFLICT);
    }
    let report = Report::load(a, start, end).await?;
    let s = snapshot(a, start, &rows, &report).await?;
    if !ready(&s, reason) {
        return Err(CONFLICT);
    }
    let advances = s["advances"].as_array().ok_or(INTERNAL)?.len();
    let draft = Draft {
        title: format!("{} 월 마감 요청", request.month),
        body: format!(
            "**결산 요약**\n\n수입 {}원 · 지출 {}원 · 순증감 {}원\n\n증빙 {}건 · 분실 공동 승인 {}건 · 미확인 0건\n\n**통장 대조**\n\n예금 잔액 {}원 · 차이 0원 · 미처리 0건\n\n**미정산 선지급 {advances}건**\n\n    {}\n\n**전체 장부 무결성 정상 · {}건**\n\n    {}\n\n공동 승인하면 이 달을 잠그고 보존용 묶음을 생성합니다.",
            report.income,
            report.expense,
            report.net,
            report.receipts.len(),
            report.losses(),
            s["bank"]["balance"].as_str().ok_or(INTERNAL)?,
            reason.unwrap_or("해당 없음"),
            rows.len(),
            s["head"].as_str().ok_or(INTERNAL)?
        ),
        department_id: a.member.department_id,
        files: vec![],
    };
    let id = DocumentId::generate();
    let mut doc = Document::new(id, &a.member, draft)?;
    let target = doc.submit(book, &a.member, DocumentVersionId::generate())?;
    sqlx::query("INSERT INTO documents(id,org_id,term_id,created_by,kind,matter) VALUES($1,$2,$3,$4,'closing','Ordinary')")
        .bind(Uuid::from(id)).bind(a.org()).bind(a.term()).bind(a.user()).execute(&mut *a.tx).await?;
    store::submit(a, id, doc.versions().last().ok_or(INTERNAL)?).await?;
    sqlx::query("INSERT INTO closing_requests(version_id,org_id,term_id,month_start,snapshot,advance_reason) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::from(target.version)).bind(a.org()).bind(a.term()).bind(start).bind(s).bind(reason).execute(&mut *a.tx).await?;
    audit(
        a,
        "CLOSING_REQUESTED",
        "document",
        id.into(),
        None,
        &json!({"month":request.month,"target":target}),
    )
    .await?;
    Ok(documents::receipt(&doc, 1))
}
pub(super) async fn finalize(a: &mut Actor, doc: &Document) -> AuthResult<()> {
    let version = Uuid::from(doc.versions().last().ok_or(INTERNAL)?.review.target.version);
    let (org, term) = (a.org(), a.term());
    let (start, initial, reason): (Date, Value, Option<String>) = sqlx::query_as(
        "SELECT month_start,snapshot,advance_reason FROM closing_requests
        WHERE org_id=$1 AND term_id=$2 AND version_id=$3",
    )
    .bind(org)
    .bind(term)
    .bind(version)
    .fetch_one(&mut *a.tx)
    .await?;
    let rows = ledger::locked(a).await?;
    let report = Report::load(a, start, last_day(start)?).await?;
    let current = snapshot(a, start, &rows, &report).await?;
    if !ready(&current, reason.as_deref()) || initial != current || closed(a, start).await? {
        return Err(CONFLICT);
    }
    sqlx::query("INSERT INTO period_closings(org_id,month_start,created_by,approval_version) VALUES($1,$2,$3,$4)")
        .bind(org).bind(start).bind(Uuid::from(doc.author())).bind(version)
        .execute(&mut *a.tx).await.map_err(expenses::conflict)?;
    let bytes = archive::build(a, version, &rows, report, &current).await?;
    sqlx::query("INSERT INTO closing_archives(version_id,payload,digest) VALUES($1,$2,sha256($2))")
        .bind(version)
        .bind(bytes)
        .execute(&mut *a.tx)
        .await?;
    sqlx::query(
        "INSERT INTO notifications(org_id,term_id,recipient,version_id,round,kind)
        SELECT $1,$2,user_id,$3,1,'archive' FROM current_memberships
        WHERE org_id=$1 AND term_id=$2 AND role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER')
        ON CONFLICT DO NOTHING",
    )
    .bind(org)
    .bind(term)
    .bind(version)
    .execute(&mut *a.tx)
    .await?;
    Ok(())
}
fn binary(bytes: Vec<u8>, mime: &str, name: &str) -> Response {
    (
        [
            ("content-type", mime),
            (
                "content-disposition",
                &format!("attachment; filename=\"{name}\""),
            ),
            ("cache-control", "no-store"),
        ],
        bytes,
    )
        .into_response()
}
pub(super) async fn download(mut a: Actor) -> AuthResult<Response> {
    if !holder(&a) {
        return Err(DENIED);
    }
    let id = Uuid::from(a.target.closing_id.ok_or(INVALID)?);
    let (data,month):(Vec<u8>,String)=sqlx::query_as("SELECT z.payload,to_char(c.month_start,'YYYY-MM') FROM closing_archives z
        JOIN document_versions v ON v.id=z.version_id JOIN period_closings c ON c.approval_version=v.id
        WHERE v.org_id=$1 AND v.term_id=$2 AND v.document_id=$3 AND z.digest=sha256(z.payload)")
        .bind(a.org()).bind(a.term()).bind(id).fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
    audit(
        &mut a,
        "CLOSING_DOWNLOADED",
        "document",
        id,
        None,
        &json!({"month":month}),
    )
    .await?;
    a.tx.commit().await?;
    Ok(binary(
        data,
        "application/zip",
        &format!("council-{month}.zip"),
    ))
}
pub(super) async fn report(mut a: Actor) -> AuthResult<Response> {
    allowed(&a)?;
    let from = a
        .filters
        .from
        .as_deref()
        .and_then(planned_date)
        .ok_or(INVALID)?;
    let to = a
        .filters
        .to
        .as_deref()
        .and_then(planned_date)
        .ok_or(INVALID)?;
    let format = a.filters.format.take().unwrap_or_else(|| "json".into());
    let term = a.term();
    Timeline::lock(&mut a.tx, term).await?;
    let (begin, last, today) = limits(&mut a).await?;
    if from > to
        || from > last.min(today)
        || to > last_day(last.min(today))?
        || from < begin.replace_day(1).map_err(|_| INVALID)?
    {
        return Err(INVALID);
    }
    let report = Report::load(&mut a, from, to).await?;
    a.tx.commit().await?;
    if format == "json" {
        return Ok(Json(report).into_response());
    }
    let (mime, name) = match format.as_str() {
        "xlsx" => (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "settlement.xlsx",
        ),
        "pdf" => ("application/pdf", "settlement.pdf"),
        "public" => ("application/pdf", "summary.pdf"),
        _ => return Err(INVALID),
    };
    let bytes = tokio::task::spawn_blocking(move || {
        if format == "xlsx" {
            output::xlsx(&report)
        } else {
            output::pdf(&report, format == "public")
        }
    })
    .await
    .map_err(|_| INTERNAL)??;
    Ok(binary(bytes, mime, name))
}

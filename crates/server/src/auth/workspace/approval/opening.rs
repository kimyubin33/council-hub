//! Approved carry-in and imported history are committed as one hash chain.
use super::*;
use core_accounting::{JournalLine, JournalRecord, expense::planned_date, opening::Opening};
use core_approval::{Document, Draft};
use core_types::{DocumentId, DocumentVersionId, JournalEntryId, JournalLineId, Money};
use receipts::posting::account;
use time::Date;

async fn today(a: &mut Actor) -> AuthResult<Date> {
    Ok(
        sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date")
            .fetch_one(&mut *a.tx)
            .await?,
    )
}
pub(super) async fn require_started(a: &mut Actor, day: Date) -> AuthResult<()> {
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM ledger_starts WHERE org_id=$1 AND starts_on<=$2)",
    )
    .bind(a.org())
    .bind(day)
    .fetch_one(&mut *a.tx)
    .await?;
    if !allowed {
        return Err(CONFLICT);
    }
    Ok(())
}
async fn status(a: &mut Actor) -> AuthResult<(bool, bool)> {
    Ok(sqlx::query_as("SELECT EXISTS(SELECT FROM ledger_starts WHERE org_id=$1),
        EXISTS(SELECT FROM opening_requests r JOIN evidence_decisions e ON e.id=r.version_id
        JOIN terms t ON t.id=r.term_id WHERE r.org_id=$1 AND e.status='Pending' AND t.closed_at IS NULL)")
        .bind(a.org()).fetch_one(&mut *a.tx).await?)
}
pub(super) async fn list(mut a: Actor) -> AuthResult {
    if !a.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term) = (a.org(), a.term());
    let state = Timeline::load(&mut a.tx, org, term).await?;
    let (opened, pending) = status(&mut a).await?;
    let mut request: Option<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',e.document_id,'data',r.payload)
        FROM opening_requests r JOIN evidence_decisions e ON e.id=r.version_id
        WHERE r.org_id=$1 AND r.term_id=$2 AND e.status IN ('Approved','Pending')
        ORDER BY (e.status='Approved') DESC LIMIT 1",
    )
    .bind(org)
    .bind(term)
    .fetch_optional(&mut *a.tx)
    .await?;
    if let Some(r) = &mut request {
        let item = store::load(&mut a, stored(r["id"].clone())?).await?;
        r["review"] = json!(documents::summary(&item, &state.book, &a.member).is_some());
    }
    let can_request = !opened && !pending && state.book.can_post_ledger(&a.member, false);
    let day = today(&mut a).await?;
    let data = json!({"opened":opened,"pending":pending,"can_request":can_request,"today":day.to_string(),"request":request});
    state.finish_read(a).await?;
    Ok(Json(data))
}

fn body(p: &Opening, day: Date) -> AuthResult<String> {
    let t = p.check(day).map_err(|_| INVALID)?;
    let hash = ring::digest::digest(
        &ring::digest::SHA256,
        &serde_json::to_vec(p).map_err(|_| INTERNAL)?,
    );
    Ok(format!(
        "**장부 시작일**　{}\n\n**첫 거래 직전 기초 잔액**　{}원\n\n**이전 장부 {}건**\n\n수입 {}원 · 지출 {}원\n\n**거래 반영 후 통장 확인액**　{}원\n\n회계 → 장부 → 장부 개시에서 전체 거래를 확인하세요. 두 번째 승인과 동시에 개시하고 다시 가져올 수 없습니다.\n\n**개시 자료 SHA-256**\n\n    {}",
        p.date,
        p.initial,
        p.rows.len(),
        t.income,
        t.expense,
        p.verified,
        data_encoding::HEXLOWER.encode(hash.as_ref())
    ))
}

pub(super) async fn propose(a: &mut Actor, book: &Delegations, data: Value) -> AuthResult<Value> {
    if !book.can_post_ledger(&a.member, false) {
        return Err(DENIED);
    }
    let p: Opening = input(data)?;
    let draft = Draft {
        title: format!("장부 개시 요청 · {}", p.date),
        body: body(&p, today(a).await?)?,
        department_id: a.member.department_id,
        files: vec![],
    };
    let (org, term, user) = (a.org(), a.term(), a.user());
    let head: i64 = sqlx::query_scalar("SELECT last_seq FROM journal_head_locked($1)")
        .bind(org)
        .fetch_one(&mut *a.tx)
        .await?;
    if head != 0 || status(a).await? != (false, false) {
        return Err(CONFLICT);
    }
    let id = DocumentId::generate();
    let mut doc = Document::new(id, &a.member, draft)?;
    let target = doc.submit(book, &a.member, DocumentVersionId::generate())?;
    sqlx::query("INSERT INTO documents(id,org_id,term_id,created_by,kind,matter) VALUES($1,$2,$3,$4,'opening','Ordinary')")
        .bind(Uuid::from(id)).bind(org).bind(term).bind(user).execute(&mut *a.tx).await?;
    store::submit(a, id, doc.versions().last().ok_or(INTERNAL)?).await?;
    sqlx::query(
        "INSERT INTO opening_requests(version_id,org_id,term_id,payload) VALUES($1,$2,$3,$4)",
    )
    .bind(Uuid::from(target.version))
    .bind(org)
    .bind(term)
    .bind(json!(p))
    .execute(&mut *a.tx)
    .await?;
    audit(
        a,
        "OPENING_REQUESTED",
        "document",
        id.into(),
        None,
        &json!({"target":target,"rows":p.rows.len()}),
    )
    .await?;
    Ok(documents::receipt(&doc, 1))
}

pub(super) async fn finalize(a: &mut Actor, doc: &Document) -> AuthResult<()> {
    let v = doc.versions().last().ok_or(INTERNAL)?;
    let version = Uuid::from(v.review.target.version);
    let (org, term) = (a.org(), a.term());
    let data: Value = sqlx::query_scalar(
        "SELECT payload FROM opening_requests WHERE org_id=$1 AND term_id=$2 AND version_id=$3",
    )
    .bind(org)
    .bind(term)
    .bind(version)
    .fetch_one(&mut *a.tx)
    .await?;
    let p: Opening = stored(data)?;
    if body(&p, today(a).await?)? != v.content.body {
        return Err(CONFLICT);
    }
    let start = planned_date(&p.date).ok_or(INVALID)?;
    let initial = p.initial.parse::<i64>().map_err(|_| INVALID)?;
    let count = p.rows.len() as i64 + i64::from(initial > 0);
    sqlx::query("INSERT INTO ledger_starts(org_id,term_id,version_id,starts_on,initial,last_seq) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(org).bind(term).bind(version).bind(start).bind(initial).bind(count)
        .execute(&mut *a.tx).await.map_err(expenses::conflict)?;
    let bank = account(a, "council.bank", "학생회 예금", "asset").await?;
    let equity = account(a, "council.opening", "기초 이월금", "equity").await?;
    let income = account(a, "council.history.income", "이전 장부 수입", "income").await?;
    let expense = account(a, "council.history.expense", "이전 장부 지출", "expense").await?;
    let micros: i64 =
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&mut *a.tx)
            .await?;
    let mut prev_hash = [0; 32];
    for n in 0..count {
        let (entry_date, description, delta, counter) = if n == 0 && initial > 0 {
            (start, format!("기초 이월금 · {initial}원"), initial, equity)
        } else {
            let row = &p.rows[(n - i64::from(initial > 0)) as usize];
            let delta = row.delta.parse::<i64>().map_err(|_| INVALID)?;
            (
                planned_date(&row.date).ok_or(INVALID)?,
                format!("이전 장부 · {}", row.memo),
                delta,
                if delta > 0 { income } else { expense },
            )
        };
        let amount = Money::new(delta.checked_abs().ok_or(INVALID)?).map_err(|_| INVALID)?;
        let id = JournalEntryId::generate();
        let (debit, credit) = if delta > 0 {
            (bank, counter)
        } else {
            (counter, bank)
        };
        let line = |account_id, debit, credit| JournalLine {
            id: JournalLineId::generate(),
            entry_id: id,
            account_id,
            budget_line_id: None,
            debit,
            credit,
        };
        let mut record = JournalRecord {
            id,
            org_id: a.member.org_id,
            seq: n + 1,
            entry_date,
            description,
            expense_id: None,
            reverses_entry_id: None,
            created_by: doc.author(),
            created_at_micros: micros,
            prev_hash,
            hash: [0; 32],
            lines: vec![
                line(debit, amount, Money::ZERO),
                line(credit, Money::ZERO, amount),
            ],
        };
        record.hash = record.calculated_hash().map_err(|_| INTERNAL)?;
        db::journal::append(&mut a.tx, &record)
            .await
            .map_err(expenses::conflict)?;
        prev_hash = record.hash;
    }
    audit(
        a,
        "LEDGER_OPENED",
        "document",
        doc.id().into(),
        None,
        &json!({"version":version,"entries":count}),
    )
    .await?;
    Ok(())
}

//! Public accounting facts are scoped to the selected term, independent of
//! department room grants. Originals still require the evidence permission.
use super::*;
use core_accounting::{JournalLine, JournalRecord, Seal, verify_chain};
use core_types::{JournalEntryId, JournalLineId};
use serde::Deserialize;
use time::Date;

fn readable(a: &Actor) -> AuthResult<()> {
    if !a.member.can_read_records() {
        return Err(DENIED);
    }
    Ok(())
}

pub(in crate::auth::workspace) async fn ai_entry(
    a: &mut Actor,
    id: JournalEntryId,
) -> AuthResult<ai::amounts::Sheet> {
    use ai::amounts::{Figure, Sheet, Source};
    readable(a)?;
    let (seq, date, income, expense, balance): (String, Date, String, String, String) =
        sqlx::query_as(
            "SELECT m.seq::text,m.entry_date,m.income::text,m.expense::text,m.balance::text
         FROM ledger_scope s JOIN ledger_amounts m ON (m.org_id,m.id)=(s.org_id,s.id)
         WHERE s.org_id=$1 AND s.term_id=$2 AND s.id=$3",
        )
        .bind(a.org())
        .bind(a.term())
        .bind(Uuid::from(id))
        .fetch_optional(&mut *a.tx)
        .await?
        .ok_or(MISSING)?;
    let amount = |s: String| s.parse::<i128>().map_err(|_| INTERNAL);
    Ok(Sheet {
        source: Source::Ledger { id },
        label: format!("전표 {seq} · {date}"),
        figures: vec![
            Figure::new("수입액", amount(income)?),
            Figure::new("지출액", amount(expense)?),
            Figure::new("전표 잔액", amount(balance)?),
        ],
    })
}

pub(super) async fn list(mut a: Actor) -> AuthResult {
    readable(&a)?;
    let (org, term) = (a.org(), a.term());
    Timeline::lock(&mut a.tx, term).await?;
    let today: Date =
        sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date")
            .fetch_one(&mut *a.tx)
            .await?;
    let rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
        'id',e.id,'seq',e.seq::text,'date',e.entry_date,'description',e.description,
        'department_id',x.department_id,'department',d.name,'line_id',l.id,'line',l.name,'semester',l.semester,
        'income',m.income::text,'expense',m.expense::text,'balance',m.balance::text,
        'original_id',o.id,'original_seq',o.seq::text,'reverse_id',c.id,'reverse_seq',c.seq::text,
        'title',v.title,'version',v.number,
        'numbers',ARRAY(SELECT r.number FROM receipts r WHERE r.id=ANY(s.receipt_ids) ORDER BY r.captured_on,r.serial))
        FROM ledger_scope z JOIN journal_entries e ON e.id=z.id JOIN ledger_amounts m ON m.id=e.id
        LEFT JOIN journal_entries o ON o.id=e.reverses_entry_id
        LEFT JOIN journal_entries c ON c.reverses_entry_id=e.id
        LEFT JOIN expense_requests x ON x.id=e.expense_id
        LEFT JOIN ledger_starts h ON h.org_id=e.org_id AND coalesce(o.seq,e.seq)<=h.last_seq
        LEFT JOIN document_versions v ON v.id=coalesce(x.version_id,h.version_id)
        LEFT JOIN budget_lines l ON l.id=x.line_id LEFT JOIN departments d ON d.id=x.department_id
        LEFT JOIN settlement_state s ON s.expense_id=x.id
        WHERE z.org_id=$1 AND z.term_id=$2 ORDER BY e.entry_date DESC,e.seq DESC")
        .bind(org).bind(term).fetch_all(&mut *a.tx).await?;
    let opened: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM ledger_starts WHERE org_id=$1)")
            .bind(org)
            .fetch_one(&mut *a.tx)
            .await?;
    a.tx.commit().await?;
    Ok(Json(
        json!({"today":today.to_string(),"rows":rows,"opened":opened}),
    ))
}

#[derive(sqlx::FromRow)]
struct Source {
    expense_id: Option<Uuid>,
    spender: Option<Uuid>,
    approved: bool,
    offset: bool,
    entry_date: Date,
    hash: String,
    prev_hash: String,
    created_by: String,
    created_at: String,
}
impl Source {
    fn permitted(&self, a: &Actor, book: &Delegations) -> bool {
        self.spender != Some(a.user()) && book.can_post_ledger(&a.member, self.approved)
    }
}
async fn source(a: &mut Actor, id: Uuid) -> AuthResult<Source> {
    // Include delegated signatures, the approved supplement and any approved
    // loss documents actually relied on by this settlement.
    sqlx::query_as("SELECT e.expense_id,v.created_by AS spender,
        EXISTS(SELECT FROM approval_steps p WHERE p.reviewer=$4 AND p.decision='Approved'
          AND (p.version_id IN (v.id,s.supplement) OR p.version_id IN
            (SELECT w.version_id FROM receipt_losses w JOIN evidence_decisions ed ON ed.id=w.version_id
             WHERE w.receipt_id=ANY(s.receipt_ids) AND ed.status='Approved'))) AS approved,
        (e.reverses_entry_id IS NOT NULL OR EXISTS(SELECT FROM journal_entries c WHERE c.reverses_entry_id=e.id)
          OR (e.seq=1 AND h.initial>0)) IS TRUE AS offset,
        e.entry_date,encode(e.hash,'hex') AS hash,encode(e.prev_hash,'hex') AS prev_hash,
        u.name AS created_by,to_char(e.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI') AS created_at
        FROM ledger_scope z JOIN journal_entries e ON e.id=z.id JOIN users u ON u.id=e.created_by
        LEFT JOIN ledger_starts h ON h.org_id=e.org_id AND e.seq<=h.last_seq
        LEFT JOIN expense_requests x ON x.id=e.expense_id LEFT JOIN document_versions v ON v.id=coalesce(x.version_id,h.version_id)
        LEFT JOIN settlement_state s ON s.expense_id=x.id
        WHERE z.org_id=$1 AND z.term_id=$2 AND z.id=$3")
        .bind(a.org()).bind(a.term()).bind(id).bind(a.user()).fetch_optional(&mut *a.tx).await?.ok_or(MISSING)
}

pub(super) async fn detail(mut a: Actor) -> AuthResult {
    readable(&a)?;
    let id = Uuid::from(a.target.entry_id.ok_or(INVALID)?);
    let (org, term) = (a.org(), a.term());
    let state = if a.member.role == Role::Treasurer && !a.member.archived {
        Some(Timeline::load(&mut a.tx, org, term).await?)
    } else {
        Timeline::lock(&mut a.tx, term).await?;
        None
    };
    let source = source(&mut a, id).await?;
    let can_reverse = !source.offset
        && state
            .as_ref()
            .is_some_and(|s| source.permitted(&a, &s.book));
    let lines: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
        'name',a.name,'code',a.code,'debit',l.debit::text,'credit',l.credit::text)
        FROM journal_lines l JOIN accounts a ON a.id=l.account_id WHERE l.entry_id=$1
        ORDER BY l.debit DESC,l.id",
    )
    .bind(id)
    .fetch_all(&mut *a.tx)
    .await?;
    // The table's direct 결의서 link opens the first paper. UUID ordering
    // alone can put a loss report or a supplement before the original.
    let documents:Vec<Value>=sqlx::query_scalar("WITH linked AS (
        SELECT version_id FROM expense_requests WHERE id=$1
        UNION SELECT h.version_id FROM ledger_starts h JOIN journal_entries e ON e.org_id=h.org_id
            LEFT JOIN journal_entries o ON o.id=e.reverses_entry_id
            WHERE e.id=$4 AND coalesce(o.seq,e.seq)<=h.last_seq
        UNION SELECT supplement FROM settlement_state WHERE expense_id=$1
        UNION SELECT w.version_id FROM settlement_state s JOIN receipt_losses w ON w.receipt_id=ANY(s.receipt_ids)
          JOIN evidence_decisions ed ON ed.id=w.version_id WHERE s.expense_id=$1 AND ed.status='Approved')
        SELECT jsonb_build_object('id',v.id,'title',v.title,'number',v.number,'body',r.body,
          'steps',(SELECT jsonb_agg(jsonb_build_object('kind',p.kind,'name',u.name,'delegated',p.delegation_id IS NOT NULL,
           'at',to_char(p.decided_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI')) ORDER BY p.position)
          FROM approval_steps p JOIN users u ON u.id=p.reviewer
          WHERE p.version_id=v.id AND p.round=1 AND p.decision='Approved'))
        FROM linked JOIN document_versions v ON v.id=linked.version_id
        JOIN official_records r ON r.id=v.id AND r.org_id=v.org_id AND r.term_id=v.term_id
        WHERE v.org_id=$2 AND v.term_id=$3
        ORDER BY (v.id=(SELECT version_id FROM expense_requests WHERE id=$1)) DESC,v.id")
        .bind(source.expense_id).bind(org).bind(term).bind(id).fetch_all(&mut *a.tx).await?;
    let originals = receipts::staff(&a.member) || source.spender == Some(a.user());
    let receipts:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('number',r.number,'id',CASE WHEN $2 THEN r.id END,
        'lost',r.status='Lost','amount',r.amount::text) FROM settlement_state s
        JOIN receipt_state r ON r.id=ANY(s.receipt_ids) WHERE s.expense_id=$1 ORDER BY r.captured_on,r.serial")
        .bind(source.expense_id).bind(originals).fetch_all(&mut *a.tx).await?;
    let result = json!({"id":id,"can_reverse":can_reverse,"created_by":source.created_by,"created_at":source.created_at,
        "hash":source.hash,"prev_hash":source.prev_hash,"lines":lines,"documents":documents,"receipts":receipts});
    if let Some(s) = state {
        s.finish_read(a).await?
    } else {
        a.tx.commit().await?
    }
    Ok(Json(result))
}

// A stable organization-wide head also covers concurrent postings in other terms.
pub(super) async fn locked(a: &mut Actor) -> AuthResult<Vec<JournalRecord>> {
    sqlx::query("SELECT * FROM journal_head_locked($1)")
        .bind(a.org())
        .execute(&mut *a.tx)
        .await?;
    Ok(db::journal::load(&mut a.tx, a.member.org_id).await?)
}
pub(super) async fn check(
    a: &mut Actor,
    rows: &[JournalRecord],
) -> AuthResult<Result<(Seal, usize), i64>> {
    let proof = verify_chain(a.member.org_id, rows, None);
    let seals: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT seal_seq,seal_hash FROM period_closings WHERE org_id=$1 ORDER BY seal_seq",
    )
    .bind(a.org())
    .fetch_all(&mut *a.tx)
    .await?;
    let mut first = proof.as_ref().err().map(|e| e.seq);
    for (seq, hash) in &seals {
        let expected = if *seq == 0 {
            Some([0; 32])
        } else {
            usize::try_from(seq - 1)
                .ok()
                .and_then(|i| rows.get(i))
                .map(|r| r.hash)
        };
        if expected.as_ref().map(|h| h.as_slice()) != Some(hash.as_slice()) {
            let bad = (*seq).min(rows.len() as i64 + 1);
            first = Some(first.map_or(bad, |prior| prior.min(bad)));
        }
    }
    if let Some(bad) = first {
        return Ok(Err(bad));
    }
    Ok(Ok((proof.map_err(|_| INTERNAL)?, seals.len())))
}

pub(super) async fn verify(mut a: Actor) -> AuthResult {
    readable(&a)?;
    let rows = locked(&mut a).await?;
    let result = match check(&mut a, &rows).await? {
        Ok((head, seals)) => json!({"ok":true,"count":head.seq.to_string(),"seals":seals}),
        Err(seq) => json!({"ok":false,"first":seq.to_string()}),
    };
    a.tx.commit().await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reversal {
    entry_id: JournalEntryId,
    date: String,
    reason: String,
}

pub(super) async fn reverse(a: &mut Actor, book: &Delegations, body: Value) -> AuthResult<Value> {
    if !book.can_post_ledger(&a.member, false) {
        return Err(DENIED);
    }
    let request: Reversal = input(body)?;
    let reason = nonempty(&request.reason, 500)?;
    let date = core_accounting::expense::planned_date(&request.date).ok_or(INVALID)?;
    let rows = locked(a).await?;
    let original = source(a, request.entry_id.into()).await?;
    if !original.permitted(a, book) {
        return Err(DENIED);
    }
    if original.offset {
        return Err(CONFLICT);
    }
    let (today,created_at_micros):(Date,i64)=sqlx::query_as(
        "SELECT (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date,(extract(epoch FROM clock_timestamp())*1000000)::bigint")
        .fetch_one(&mut *a.tx).await?;
    if date < original.entry_date || date > today {
        return Err(INVALID);
    }
    let (head, _) = check(a, &rows).await?.map_err(|_| CONFLICT)?;
    let prior = rows
        .iter()
        .find(|r| r.id == request.entry_id)
        .ok_or(MISSING)?;
    let id = JournalEntryId::generate();
    let mut record = JournalRecord {
        id,
        org_id: head.org_id,
        seq: head.seq.checked_add(1).ok_or(INTERNAL)?,
        entry_date: date,
        description: reason.to_owned(),
        created_by: a.member.user_id,
        created_at_micros,
        expense_id: prior.expense_id,
        reverses_entry_id: Some(prior.id),
        prev_hash: head.hash,
        hash: [0; 32],
        lines: prior
            .lines
            .iter()
            .map(|l| JournalLine {
                id: JournalLineId::generate(),
                entry_id: id,
                account_id: l.account_id,
                budget_line_id: l.budget_line_id,
                debit: l.credit,
                credit: l.debit,
            })
            .collect(),
    };
    record.hash = record.calculated_hash().map_err(|_| INTERNAL)?;
    db::journal::append(&mut a.tx, &record)
        .await
        .map_err(expenses::conflict)?;
    Ok(json!({"id":id,"seq":record.seq.to_string(),"original_id":prior.id}))
}

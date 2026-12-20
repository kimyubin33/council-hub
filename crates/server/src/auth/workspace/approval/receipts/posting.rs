use super::*;
use core_accounting::{JournalLine, JournalRecord, Resolution, Settlement};
use core_types::{AccountId, JournalEntryId, JournalLineId};

pub(in crate::auth::workspace::approval) async fn account(
    a: &mut Actor,
    code: &str,
    name: &str,
    kind: &str,
) -> AuthResult<AccountId> {
    sqlx::query("INSERT INTO accounts(org_id,code,name,kind) VALUES($1,$2,$3,$4) ON CONFLICT(org_id,code) DO NOTHING")
        .bind(a.org()).bind(code).bind(name).bind(kind).execute(&mut *a.tx).await?;
    typed(
        sqlx::query_scalar("SELECT id FROM accounts WHERE org_id=$1 AND code=$2 AND kind=$3")
            .bind(a.org())
            .bind(code)
            .bind(kind)
            .fetch_optional(&mut *a.tx)
            .await?
            .ok_or(CONFLICT)?,
    )
}
pub(super) async fn finalize(a: &mut Actor, book: &Delegations, x: &Expense) -> AuthResult<Value> {
    let (settlement,won,ids,supplement):(Uuid,i64,Vec<Uuid>,Option<Uuid>)=sqlx::query_as(
        "SELECT id,actual,receipt_ids,supplement FROM settlement_state WHERE expense_id=$1 AND status='Submitted'")
        .bind(x.id).fetch_optional(&mut *a.tx).await?.ok_or(CONFLICT)?;
    if (won > x.amount) != supplement.is_some() {
        return Err(CONFLICT);
    }
    if let Some(version) = supplement {
        let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM evidence_decisions d JOIN documents m ON m.id=d.document_id
            WHERE d.id=$1 AND d.status='Approved' AND m.kind='supplement' AND m.created_by=$2
            AND NOT EXISTS(SELECT FROM approval_steps WHERE version_id=d.id AND reviewer IN ($2,$3)))")
            .bind(version).bind(x.spender).bind(a.user()).fetch_one(&mut *a.tx).await?;
        if !ok {
            return Err(DENIED);
        }
    }
    let mut receipts = Vec::new();
    for id in ids {
        let (r, status) = recover(a, x, id).await?;
        if !matches!(status.as_str(), "Confirmed" | "Lost") {
            return Err(CONFLICT);
        }
        receipts.push(r)
    }
    let actual = money(won)?;
    let expense: ExpenseId = typed(x.id)?;
    let doc = store::load(a, typed(x.document_id)?).await?.doc;
    let resolution = Resolution {
        expense,
        approval: reference(&doc)?,
    };
    Settlement {
        expense,
        actual,
        receipts: &receipts,
    }
    .check_posting(book, &a.member, resolution, &doc)
    .map_err(|err| {
        if err == core_accounting::Error::Forbidden {
            DENIED
        } else {
            CONFLICT
        }
    })?;
    let entry_date = receipts
        .iter()
        .filter_map(|r| r.details().ok())
        .map(|d| d.spent_on)
        .max()
        .ok_or(CONFLICT)?;
    // An expense can include several dates. None may predate the book.
    let first = receipts
        .iter()
        .filter_map(|r| r.details().ok())
        .map(|d| d.spent_on)
        .min()
        .ok_or(CONFLICT)?;
    opening::require_started(a, first).await?;
    let (seq,prev,created):(i64,Vec<u8>,i64)=sqlx::query_as(
        "SELECT last_seq,last_hash,(extract(epoch FROM clock_timestamp())*1000000)::bigint FROM journal_head_locked($1)")
        .bind(a.org()).fetch_one(&mut *a.tx).await?;
    // One entry per expense. An earlier receipt must not bypass a closed month.
    let valid:bool=sqlx::query_scalar("SELECT p.allocated>=p.spent+p.reserved AND h.amount>=$2
        AND NOT EXISTS (SELECT FROM receipt_state r LEFT JOIN period_closings c ON c.org_id=r.org_id
            AND c.month_start=date_trunc('month',r.spent_on::timestamp)::date
            WHERE r.expense_id=$1 AND r.status NOT IN ('Mismatch','Excluded') AND (c.org_id IS NOT NULL OR r.id<>ALL(s.receipt_ids)))
        FROM effective_reservations h JOIN budget_positions p ON p.id=h.line_id
        JOIN settlement_state s ON s.expense_id=h.expense_id WHERE h.expense_id=$1")
        .bind(x.id).bind(won).fetch_one(&mut *a.tx).await?;
    if !valid {
        return Err(CONFLICT);
    }
    let debit = account(a, "council.expense", "학생회 사업비", "expense").await?;
    let credit = match x.payment.as_str() {
        "personal" => account(a, "council.payable", "개인 대납 미지급금", "liability").await?,
        "advance" => account(a, "council.advance", "가지급금", "asset").await?,
        "card" | "transfer" => account(a, "council.bank", "학생회 예금", "asset").await?,
        _ => return Err(INTERNAL),
    };
    let id = JournalEntryId::generate();
    let mut record = JournalRecord {
        id,
        org_id: a.member.org_id,
        seq: seq.checked_add(1).ok_or(INTERNAL)?,
        entry_date,
        description: x.title.clone(),
        expense_id: Some(expense),
        reverses_entry_id: None,
        created_by: a.member.user_id,
        created_at_micros: created,
        prev_hash: prev.try_into().map_err(|_| INTERNAL)?,
        hash: [0; 32],
        lines: vec![
            JournalLine {
                id: JournalLineId::generate(),
                entry_id: id,
                account_id: debit,
                budget_line_id: Some(typed(x.line_id)?),
                debit: actual,
                credit: Money::ZERO,
            },
            JournalLine {
                id: JournalLineId::generate(),
                entry_id: id,
                account_id: credit,
                budget_line_id: None,
                credit: actual,
                debit: Money::ZERO,
            },
        ],
    };
    record.hash = record.calculated_hash().map_err(|_| INTERNAL)?;
    db::journal::append(&mut a.tx, &record)
        .await
        .map_err(expenses::conflict)?;
    let result = json!({"entry_id":id,"settlement_id":settlement,"seq":record.seq});
    audit(
        a,
        "SETTLEMENT_POSTED",
        "settlement",
        settlement,
        None,
        &result,
    )
    .await?;
    Ok(result)
}

//! Store and reload the exact rows produced by core-accounting. Business
//! authorization and document lookups belong to the server transaction.
use core_accounting::{JournalLine, JournalRecord};
use core_types::{Money, OrgId};
use sqlx::{Connection, PgConnection, Row};
use time::OffsetDateTime;
use uuid::Uuid;

fn invalid() -> sqlx::Error {
    sqlx::Error::Protocol("장부 전표 형식 또는 해시가 올바르지 않습니다.".into())
}

/// Production connections must not be able to edit committed history, even
/// through inherited grants or a single updatable column.
pub async fn runtime_role_ok<'e>(db: impl sqlx::PgExecutor<'e>) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT bool_and(
             has_table_privilege(t, 'SELECT') AND has_table_privilege(t, 'INSERT')
             AND NOT has_any_column_privilege(t, 'UPDATE')
             AND NOT has_table_privilege(t, 'DELETE,TRUNCATE,TRIGGER')
         ) AND has_table_privilege('journal_writers','SELECT')
           AND has_table_privilege('journal_writers','INSERT')
           AND has_column_privilege('journal_writers','org_id','UPDATE')
           AND has_table_privilege('receipt_state','SELECT')
           AND has_table_privilege('settlement_state','SELECT')
           AND has_table_privilege('evidence_decisions','SELECT')
           AND has_table_privilege('effective_reservations','SELECT')
           AND has_table_privilege('budget_positions','SELECT')
           AND has_table_privilege('ledger_scope','SELECT')
           AND has_table_privilege('ledger_amounts','SELECT')
           AND has_table_privilege('bank_postings','SELECT')
           AND has_table_privilege('bank_current','SELECT')
           AND has_table_privilege('bank_pairs','SELECT')
           AND has_table_privilege('bank_results','SELECT')
           AND has_table_privilege('closing_obligations','SELECT')
           AND has_table_privilege('budget_lines','SELECT')
           AND has_table_privilege('budget_lines','INSERT')
           AND has_any_column_privilege('budget_lines','UPDATE')
           AND NOT has_table_privilege('budget_lines','DELETE,TRUNCATE,TRIGGER')
           AND has_table_privilege('orgs','SELECT')
           AND has_any_column_privilege('orgs','UPDATE')
         FROM unnest(ARRAY['journal_entries','journal_lines','audit_log','period_closings',
                           'budgets','budget_changes','budget_proposals','expense_requests','budget_reservations',
                           'accounts','receipts','receipt_deliveries','receipt_checks','receipt_losses','receipt_exclusions',
                           'binders','settlements','inspection_items','inspection_results',
                           'bank_statements','reconciliations','closing_requests','closing_archives',
                           'opening_requests','ledger_starts']) t",
    )
    .fetch_one(db)
    .await
}

/// Append a server-prepared record in a transaction or nested savepoint.
/// A stale sequence or previous hash is rejected. Reload under the organization
/// lock before retrying. The outer commit must succeed before reporting success.
pub async fn append(conn: &mut PgConnection, record: &JournalRecord) -> Result<(), sqlx::Error> {
    if record.lines.len() < 2
        || record.lines.iter().any(|line| line.entry_id != record.id)
        || record.calculated_hash() != Ok(record.hash)
    {
        return Err(invalid());
    }
    let created =
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(record.created_at_micros) * 1000)
            .map_err(|_| invalid())?;
    let mut tx = conn.begin().await?;
    sqlx::query(
        "INSERT INTO journal_entries(id,org_id,seq,entry_date,description,expense_id,
            reverses_entry_id,created_by,created_at,prev_hash,hash)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(Uuid::from(record.id))
    .bind(Uuid::from(record.org_id))
    .bind(record.seq)
    .bind(record.entry_date)
    .bind(&record.description)
    .bind(record.expense_id.map(Uuid::from))
    .bind(record.reverses_entry_id.map(Uuid::from))
    .bind(Uuid::from(record.created_by))
    .bind(created)
    .bind(record.prev_hash.as_slice())
    .bind(record.hash.as_slice())
    .execute(&mut *tx)
    .await?;

    for line in &record.lines {
        sqlx::query(
            "INSERT INTO journal_lines(id,org_id,entry_id,account_id,budget_line_id,debit,credit)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(Uuid::from(line.id))
        .bind(Uuid::from(record.org_id))
        .bind(Uuid::from(line.entry_id))
        .bind(Uuid::from(line.account_id))
        .bind(line.budget_line_id.map(Uuid::from))
        .bind(line.debit.won())
        .bind(line.credit.won())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

fn typed<T: TryFrom<Uuid>>(id: Uuid) -> Result<T, sqlx::Error> {
    T::try_from(id).map_err(|_| invalid())
}

/// A single snapshot ordered by organization sequence and line ID. LEFT JOIN
/// retains even a damaged header without lines for core_accounting::verify_chain.
pub async fn load(conn: &mut PgConnection, org: OrgId) -> Result<Vec<JournalRecord>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT e.id, e.seq, e.entry_date, e.description, e.expense_id, e.reverses_entry_id,
            e.created_by, e.created_at, e.prev_hash, e.hash, l.id AS line_id, l.account_id,
            l.budget_line_id, l.debit, l.credit
         FROM journal_entries e LEFT JOIN journal_lines l ON l.entry_id=e.id
         WHERE e.org_id=$1 ORDER BY e.seq,l.id",
    )
    .bind(Uuid::from(org))
    .fetch_all(conn)
    .await?;
    let mut records: Vec<JournalRecord> = Vec::new();
    for row in rows {
        let id = typed(row.try_get("id")?)?;
        if records.last().is_none_or(|record| record.id != id) {
            let created: OffsetDateTime = row.try_get("created_at")?;
            records.push(JournalRecord {
                id,
                org_id: org,
                seq: row.try_get("seq")?,
                entry_date: row.try_get("entry_date")?,
                description: row.try_get("description")?,
                expense_id: row
                    .try_get::<Option<Uuid>, _>("expense_id")?
                    .map(typed)
                    .transpose()?,
                reverses_entry_id: row
                    .try_get::<Option<Uuid>, _>("reverses_entry_id")?
                    .map(typed)
                    .transpose()?,
                created_by: typed(row.try_get("created_by")?)?,
                created_at_micros: i64::try_from(created.unix_timestamp_nanos() / 1000)
                    .map_err(|_| invalid())?,
                prev_hash: row
                    .try_get::<Vec<u8>, _>("prev_hash")?
                    .try_into()
                    .map_err(|_| invalid())?,
                hash: row
                    .try_get::<Vec<u8>, _>("hash")?
                    .try_into()
                    .map_err(|_| invalid())?,
                lines: Vec::new(),
            });
        }
        if let Some(line_id) = row.try_get::<Option<Uuid>, _>("line_id")? {
            records
                .last_mut()
                .ok_or_else(invalid)?
                .lines
                .push(JournalLine {
                    id: typed(line_id)?,
                    entry_id: id,
                    account_id: typed(row.try_get("account_id")?)?,
                    budget_line_id: row
                        .try_get::<Option<Uuid>, _>("budget_line_id")?
                        .map(typed)
                        .transpose()?,
                    debit: Money::new(row.try_get("debit")?).map_err(|_| invalid())?,
                    credit: Money::new(row.try_get("credit")?).map_err(|_| invalid())?,
                });
        }
    }
    Ok(records)
}

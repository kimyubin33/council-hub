//! One council deposit account. The organization lock spans the latest
//! statement lookup, cross-month reservations, and revision insert.
use super::*;
use core_accounting::bank::{self, Action, Link, Movement, Posting, Statement};
use core_types::StatementId;
use serde::Deserialize;
use time::Date;

async fn lock(a: &mut Actor) -> AuthResult<()> {
    sqlx::query("SELECT * FROM journal_head_locked($1)")
        .bind(a.org())
        .execute(&mut *a.tx)
        .await?;
    Ok(())
}

pub(super) async fn list(mut a: Actor) -> AuthResult {
    if !a.member.can_read_records() {
        return Err(DENIED);
    }
    let (org, term) = (a.org(), a.term());
    Timeline::lock(&mut a.tx, term).await?;
    let cashier = a.member.role == Role::Treasurer;
    let edit = cashier && !a.member.archived;
    // Public results deliberately omit the bank name, descriptions and notes.
    let months:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
          'id',r.id,'month',to_char(r.month_start,'YYYY-MM'),'operator',u.name,'mine',r.created_by=$3,
          'bank_balance',r.closing_balance::text,'book_balance',r.book::text,'difference',r.difference::text,
          'total',r.total,'paired',r.paired,'noted',r.noted,'pending',r.pending,'unpaired',r.unpaired,
          'revision',r.revision,'closed',r.closed,
          'updated',to_char(r.updated_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'))
        FROM bank_results r JOIN users u ON u.id=r.created_by
        WHERE r.org_id=$1 AND r.term_id=$2 ORDER BY month_start DESC")
        .bind(org).bind(term).bind(a.user()).fetch_all(&mut *a.tx).await?;
    let alternate: Option<String> = if edit {
        sqlx::query_scalar(
            "SELECT u.name FROM current_memberships c JOIN users u ON u.id=c.user_id
            WHERE c.term_id=$1 AND c.user_id<>$2 AND c.role='TREASURER' ORDER BY u.id LIMIT 1",
        )
        .bind(term)
        .bind(a.user())
        .fetch_optional(&mut *a.tx)
        .await?
    } else {
        None
    };
    let presets: Vec<Value> = if edit {
        sqlx::query_scalar("SELECT DISTINCT ON (bank) jsonb_build_object('bank',bank,'columns',mapping)
             FROM bank_statements WHERE org_id=$1 AND term_id=$2 ORDER BY bank,created_at DESC,id DESC")
             .bind(org).bind(term).fetch_all(&mut *a.tx).await?
    } else {
        Vec::new()
    };
    let today: Date =
        sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date")
            .fetch_one(&mut *a.tx)
            .await?;
    a.tx.commit().await?;
    Ok(Json(
        json!({"months":months,"presets":presets,"cashier":cashier,"edit":edit,"today":today.to_string(),"alternate":alternate}),
    ))
}

#[derive(sqlx::FromRow)]
struct Current {
    id: Uuid,
    month_start: Date,
    bank: String,
    movements: Value,
    links: Value,
    revision: i32,
    closed: bool,
}
async fn current(a: &mut Actor) -> AuthResult<Current> {
    let id = Uuid::from(a.target.statement_id.ok_or(INVALID)?);
    sqlx::query_as("SELECT c.id,c.month_start,c.bank,c.movements,c.links,c.revision,p.org_id IS NOT NULL AS closed
      FROM bank_current c LEFT JOIN period_closings p ON p.org_id=c.org_id AND p.month_start=c.month_start
      WHERE c.org_id=$1 AND c.term_id=$2 AND c.id=$3")
      .bind(a.org()).bind(a.term()).bind(id).fetch_optional(&mut *a.tx).await?.ok_or(CONFLICT)
}

async fn postings(a: &mut Actor, month: Date, id: Uuid) -> AuthResult<Vec<Posting>> {
    // Boundary days are candidates, but never reuse a posting reserved by a
    // different month or reveal an entry from another term.
    let rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',p.id,'date',p.entry_date,'seq',p.seq::text,
        'description',p.description,'delta',p.delta::text)
        FROM bank_postings p WHERE p.org_id=$1 AND p.term_id=$2
        AND p.entry_date >= $3::date-3 AND p.entry_date < $3::date+interval '1 month 3 days'
        AND NOT EXISTS(SELECT FROM bank_pairs k WHERE k.org_id=p.org_id AND k.entry_id=p.id AND k.statement_id<>$4)
        AND (NOT EXISTS(SELECT FROM period_closings c WHERE c.org_id=p.org_id
               AND c.month_start=date_trunc('month',p.entry_date::timestamp)::date)
             OR EXISTS(SELECT FROM bank_pairs k WHERE k.statement_id=$4 AND k.entry_id=p.id))
        ORDER BY p.entry_date,p.seq")
        .bind(a.org()).bind(a.term()).bind(month).bind(id).fetch_all(&mut *a.tx).await?;
    rows.into_iter().map(stored).collect()
}
pub(super) async fn detail(mut a: Actor) -> AuthResult {
    if a.member.role != Role::Treasurer {
        return Err(DENIED);
    }
    let term = a.term();
    Timeline::lock(&mut a.tx, term).await?;
    lock(&mut a).await?;
    let c = current(&mut a).await?;
    let ledger = postings(&mut a, c.month_start, c.id).await?;
    let out = json!({"id":c.id,"bank":c.bank,"revision":c.revision,"rows":c.movements,"links":c.links,
        "postings":ledger,"edit":!c.closed&&!a.member.archived});
    a.tx.commit().await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    statement: Statement,
    replace: Option<StatementId>,
    revision: Option<i32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    revision: i32,
    action: Action,
}

async fn import(a: &mut Actor, request: Import) -> AuthResult<(Uuid, Date, Vec<Movement>)> {
    let s = request.statement;
    let month = s.month().ok_or(INVALID)?;
    let last = s.rows.last().ok_or(INVALID)?;
    let end = core_accounting::expense::planned_date(&last.date).ok_or(INVALID)?;
    let (org, term, user) = (a.org(), a.term(), a.user());
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM terms t WHERE org_id=$1 AND id=$2
        AND least(t.starts_on,(SELECT s.starts_on FROM ledger_starts s WHERE s.term_id=t.id AND s.last_seq>0))<$3::date+interval '1 month' AND ends_on>=$3
        AND $4::date<=(clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date)",
    )
    .bind(org)
    .bind(term)
    .bind(month)
    .bind(end)
    .fetch_one(&mut *a.tx)
    .await?;
    if !allowed {
        return Err(INVALID);
    }
    let closed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM period_closings WHERE org_id=$1 AND month_start=$2)",
    )
    .bind(org)
    .bind(month)
    .fetch_one(&mut *a.tx)
    .await?;
    let old: Option<(Uuid, Uuid, i32)> = sqlx::query_as(
        "SELECT id,term_id,revision FROM bank_current WHERE org_id=$1 AND month_start=$2",
    )
    .bind(org)
    .bind(month)
    .fetch_optional(&mut *a.tx)
    .await?;
    if closed
        || old.map(|v| v.0) != request.replace.map(Uuid::from)
        || old.map(|v| v.2) != request.revision
        || old.is_some_and(|v| v.1 != term)
    {
        return Err(CONFLICT);
    }
    // Count statement months, not clicks or matching revisions. Check both
    // neighbors so a retroactive replacement cannot create a run of three.
    let repeated:bool=sqlx::query_scalar("WITH owners AS (
        SELECT month_start,created_by FROM bank_current WHERE org_id=$1 AND month_start<>$2
        UNION ALL SELECT $2::date,$3::uuid
      ), neighbors AS (
        SELECT month_start,created_by,
        lag(created_by) OVER w AS prev,lag(created_by,2) OVER w AS prev2,
        lead(created_by) OVER w AS next,lead(created_by,2) OVER w AS next2
        FROM owners WINDOW w AS (ORDER BY month_start))
        SELECT coalesce((prev=$3 AND prev2=$3) OR (prev=$3 AND next=$3) OR (next=$3 AND next2=$3),false)
        FROM neighbors WHERE month_start=$2")
        .bind(org).bind(month).bind(user).fetch_one(&mut *a.tx).await?;
    if repeated {
        return Err(CONFLICT);
    }
    let balance: i64 = last.balance.parse().map_err(|_| INVALID)?;
    let id:Uuid=sqlx::query_scalar("INSERT INTO bank_statements(org_id,term_id,month_start,bank,mapping,movements,closing_balance,created_by)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
        .bind(org).bind(term).bind(month).bind(s.bank).bind(json!(s.columns)).bind(json!(s.rows)).bind(balance).bind(user)
        .fetch_one(&mut *a.tx).await?;
    Ok((id, month, s.rows))
}

pub(super) async fn change(a: &mut Actor, command: Command, body: Value) -> AuthResult<Value> {
    if a.member.role != Role::Treasurer || a.member.archived {
        return Err(DENIED);
    }
    lock(a).await?;
    let (id, month, rows, mut links, action, revision, exclude) = match command {
        Command::ImportBank => {
            let request: Import = input(body)?;
            let replace = request.replace;
            let (id, month, rows) = import(a, request).await?;
            let links = vec![None; rows.len()];
            (
                id,
                month,
                rows,
                links,
                Action::Auto,
                1,
                replace.map(Uuid::from).unwrap_or(id),
            )
        }
        Command::MatchBank => {
            let request: Update = input(body)?;
            let c = current(a).await?;
            if c.closed || c.revision != request.revision {
                return Err(CONFLICT);
            }
            let links: Vec<Option<Link>> = stored(c.links)?;
            (
                c.id,
                c.month_start,
                stored(c.movements)?,
                links,
                request.action,
                c.revision.checked_add(1).ok_or(INTERNAL)?,
                c.id,
            )
        }
        _ => return Err(INTERNAL),
    };
    let ledger = postings(a, month, exclude).await?;
    bank::apply(&rows, &ledger, &mut links, action).ok_or(INVALID)?;
    // Undoing a March match or replacing March's file must not reopen a
    // February posting that was already used to close February.
    let frozen:Vec<Uuid>=sqlx::query_scalar("SELECT e.id FROM bank_pairs k
        JOIN journal_entries e ON e.id=k.entry_id
        JOIN period_closings c ON c.org_id=e.org_id AND c.month_start=date_trunc('month',e.entry_date::timestamp)::date
        WHERE k.org_id=$1 AND k.statement_id=$2")
        .bind(a.org()).bind(exclude).fetch_all(&mut *a.tx).await?;
    let retained: std::collections::BTreeSet<Uuid> = links
        .iter()
        .flatten()
        .filter_map(Link::entry)
        .map(Uuid::from)
        .collect();
    if frozen.iter().any(|id| !retained.contains(id)) {
        return Err(CONFLICT);
    }
    sqlx::query(
        "INSERT INTO reconciliations(org_id,term_id,statement_id,revision,links,created_by)
        VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(id)
    .bind(revision)
    .bind(json!(links))
    .bind(a.user())
    .execute(&mut *a.tx)
    .await?;
    let receipt = json!({"id":id,"revision":revision});
    audit(
        a,
        if revision == 1 {
            "BANK_IMPORT"
        } else {
            "BANK_MATCH"
        },
        "bank_statement",
        id,
        None,
        &receipt,
    )
    .await?;
    Ok(receipt)
}

use super::*;

/// Amounts remain strings across JSON and WebAssembly boundaries.
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Line {
    pub department: String,
    pub semester: i16,
    pub name: String,
    pub budget: String,
    pub spent: String,
    pub balance: String,
}
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Receipt {
    pub number: String,
    pub day: String,
    pub amount: String,
    pub seq: String,
    pub lost: bool,
    pub binder: String,
}
#[derive(Serialize)]
pub(super) struct Report {
    pub from: String,
    pub to: String,
    pub income: String,
    pub expense: String,
    pub net: String,
    pub entries: i64,
    pub lines: Vec<Line>,
    pub receipts: Vec<Receipt>,
}
impl Report {
    pub fn losses(&self) -> usize {
        self.receipts.iter().filter(|r| r.lost).count()
    }
    pub async fn load(a: &mut Actor, from: Date, to: Date) -> AuthResult<Self> {
        let (org, term) = (a.org(), a.term());
        let (income,expense,net,entries):(String,String,String,i64)=sqlx::query_as("SELECT
            coalesce(sum(m.income),0)::text,coalesce(sum(m.expense),0)::text,coalesce(sum(m.income-m.expense),0)::text,count(*)
            FROM ledger_amounts m JOIN ledger_scope z ON z.id=m.id WHERE z.org_id=$1 AND z.term_id=$2
            AND m.entry_date BETWEEN $3 AND $4").bind(org).bind(term).bind(from).bind(to).fetch_one(&mut *a.tx).await?;
        // Period spending includes offsets. Remaining is cumulative to the
        // selected date against the currently approved semester allocation.
        let lines=sqlx::query_as("SELECT d.name AS department,b.semester,b.name,b.allocated::text AS budget,
            coalesce(sum(l.debit-l.credit) FILTER(WHERE e.entry_date BETWEEN $3 AND $4),0)::text AS spent,
            (b.allocated-coalesce(sum(l.debit-l.credit) FILTER(WHERE e.entry_date<=$4),0))::text AS balance
            FROM budget_positions b JOIN departments d ON d.id=b.department_id
            LEFT JOIN journal_lines l ON l.budget_line_id=b.id LEFT JOIN journal_entries e ON e.id=l.entry_id
            WHERE b.org_id=$1 AND b.term_id=$2 GROUP BY b.id,b.semester,d.name,b.name,b.allocated
            ORDER BY b.semester,d.name,b.name,b.id")
            .bind(org).bind(term).bind(from).bind(to).fetch_all(&mut *a.tx).await?;
        let receipts=sqlx::query_as("SELECT r.number,to_char(r.spent_on,'YYYY-MM-DD') AS day,r.amount::text AS amount,
            e.seq::text AS seq,r.status='Lost' AS lost,coalesce(r.semester || '학기 ' || r.volume || '권 · ' || r.location,'') AS binder
            FROM journal_entries e JOIN settlement_state s ON s.entry_id=e.id
            JOIN receipt_state r ON r.id=ANY(s.receipt_ids)
            WHERE r.org_id=$1 AND r.term_id=$2 AND e.entry_date BETWEEN $3 AND $4
            ORDER BY r.spent_on,r.number")
            .bind(org).bind(term).bind(from).bind(to).fetch_all(&mut *a.tx).await?;
        Ok(Self {
            from: from.to_string(),
            to: to.to_string(),
            income,
            expense,
            net,
            entries,
            lines,
            receipts,
        })
    }
}

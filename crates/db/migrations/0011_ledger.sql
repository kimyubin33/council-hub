-- The accounting chain and running balance are organization-wide, but access
-- to the underlying records is checked in the term of the original posting.
CREATE VIEW ledger_scope WITH (security_invoker=true) AS
    SELECT e.id,e.org_id,e.expense_id,
        coalesce(x.term_id,(SELECT t.id FROM terms t
            WHERE t.org_id=e.org_id AND coalesce(o.entry_date,e.entry_date) BETWEEN t.starts_on AND t.ends_on
            ORDER BY t.starts_on DESC,t.id DESC LIMIT 1)) AS term_id
    FROM journal_entries e
    LEFT JOIN journal_entries o ON o.id=e.reverses_entry_id
    LEFT JOIN expense_requests x ON x.id=e.expense_id;

CREATE INDEX journal_by_date ON journal_entries(org_id,entry_date,seq);

-- Match the debit/credit conventions of core_accounting::Ledger::totals_at.
-- An offset reduces the original column. Numeric sums keep even very large
-- running balances exact. Filter the resulting rows, never the input amounts.
CREATE VIEW ledger_amounts WITH (security_invoker=true) AS
    WITH amounts AS (
        SELECT e.id,e.org_id,e.entry_date,e.seq,
            coalesce(sum(l.credit-l.debit) FILTER(WHERE a.kind='income'),0) AS income,
            coalesce(sum(l.debit-l.credit) FILTER(WHERE a.kind='expense'),0) AS expense
        FROM journal_entries e JOIN journal_lines l ON l.entry_id=e.id
        JOIN accounts a ON a.id=l.account_id GROUP BY e.id
    )
    SELECT *,sum(income-expense) OVER (PARTITION BY org_id ORDER BY entry_date,seq
        ROWS UNBOUNDED PRECEDING) AS balance FROM amounts;

-- Keep the existing document and manually published versions from 0004.
-- Journal entries use their original IDs and the finance room for access
-- hints. Never project evidence IDs, images, attachments or room messages.
CREATE OR REPLACE VIEW official_records WITH (security_invoker = true, security_barrier = true) AS
    SELECT v.id,v.org_id,v.term_id,v.room_id,r.department_id,d.name AS department,
           v.kind,v.status,v.version,v.title,v.body,v.published_at
    FROM record_versions v
    JOIN rooms r ON (r.org_id,r.term_id,r.id)=(v.org_id,v.term_id,v.room_id)
    LEFT JOIN departments d ON (d.org_id,d.term_id,d.id)=(r.org_id,r.term_id,r.department_id)
    WHERE published_at<=now() AND (
        (v.kind='document' AND v.status IN ('InReview','Approved','Rejected')) OR
        (v.kind='ledger' AND v.status='Posted') OR
        (v.kind='minutes' AND v.status='Confirmed') OR
        (v.kind='report' AND v.status IN ('Scheduled','Reported'))
    )
    UNION ALL
    SELECT v.id,v.org_id,v.term_id,r.id,d.id,d.name,'document',
        CASE WHEN 'Rejected' IN (a.decision,b.decision) THEN 'Rejected'
             WHEN a.decision='Approved' AND b.decision='Approved' THEN 'Approved'
             ELSE 'InReview' END, v.number,v.title,v.body,v.created_at
    FROM document_versions v
    JOIN LATERAL (SELECT round,department_id FROM approval_rounds
        WHERE version_id=v.id ORDER BY round DESC LIMIT 1) latest ON true
    JOIN departments d ON (d.org_id,d.term_id,d.id)=(v.org_id,v.term_id,latest.department_id)
    JOIN rooms r ON (r.org_id,r.term_id,r.department_id)=(v.org_id,v.term_id,d.id)
    JOIN approval_steps a ON (a.version_id,a.round,a.position)=(v.id,latest.round,1)
    JOIN approval_steps b ON (b.version_id,b.round,b.position)=(v.id,latest.round,2)
    UNION ALL
    SELECT e.id,e.org_id,s.term_id,r.id,x.department_id,d.name,'ledger','Posted',1,
        format('전표 %s번 · %s',e.seq,e.description),
        concat_ws(E'\n',to_char(e.entry_date,'YYYY-MM-DD') || ' · ' || e.description,
            '수입 ' || m.income || '원 · 지출 ' || m.expense || '원',
            CASE WHEN o.id IS NOT NULL THEN '원전표 ' || o.seq || '번'
                 WHEN c.id IS NOT NULL THEN '정정됨 · 정정 전표 ' || c.seq || '번' END,
            '회계 → 장부에서 #' || e.seq || ' 검색으로 분개와 승인 기록을 확인하세요.'),
        e.created_at
    FROM ledger_scope s
    JOIN journal_entries e ON e.id=s.id
    JOIN rooms r ON r.org_id=s.org_id AND r.term_id=s.term_id AND r.kind='finance'
    JOIN ledger_amounts m ON m.id=e.id
    LEFT JOIN journal_entries o ON o.id=e.reverses_entry_id
    LEFT JOIN journal_entries c ON c.reverses_entry_id=e.id
    LEFT JOIN expense_requests x ON x.id=s.expense_id
    LEFT JOIN departments d ON d.id=x.department_id
    WHERE e.created_at<=now();

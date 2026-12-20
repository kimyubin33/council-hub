-- Live projections only. No writable copies of a financial deadline.
WITH pending AS (
 SELECT v.id,v.title,v.document_id,r.round,r.requested_at
 FROM document_versions v
 JOIN official_records f ON f.id=v.id AND f.status='InReview'
 JOIN LATERAL(SELECT round,requested_at FROM approval_rounds WHERE version_id=v.id ORDER BY round DESC LIMIT 1) r ON true
 WHERE v.org_id=$1 AND v.term_id=$2
 AND NOT EXISTS(SELECT FROM document_versions newer WHERE newer.document_id=v.document_id AND newer.number>v.number)
 AND (v.created_by=$3 OR $4 OR EXISTS(SELECT FROM notifications n WHERE n.version_id=v.id
     AND n.round=r.round AND n.recipient=$3 AND n.kind='requested' AND n.resolved_at IS NULL))
), unposted AS (
 SELECT x.id,v.id version_id,v.title,v.document_id,x.payment,x.planned_on,p.spent_on
 FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
 JOIN budget_reservations h ON h.expense_id=x.id
 LEFT JOIN LATERAL(SELECT min(spent_on) spent_on FROM receipt_state
    WHERE expense_id=x.id AND status NOT IN ('Excluded','Mismatch')) p ON true
 WHERE x.org_id=$1 AND x.term_id=$2 AND ($4 OR v.created_by=$3)
 AND NOT EXISTS(SELECT FROM journal_entries e WHERE e.expense_id=x.id)
), due AS (
 SELECT id,document_id,title,'결재 기한' label,requested_at+259200 AS instant,false AS all_day,'approval' kind,
     NULL::uuid AS expense_id, id AS record_id
 FROM pending
 UNION ALL
 SELECT version_id,document_id,title,'증빙 촬영 · 예정일 기준',
    extract(epoch FROM ((planned_on+3)::timestamp AT TIME ZONE 'Asia/Seoul'))::bigint,true,'photo',id,version_id
 FROM unposted WHERE spent_on IS NULL
 UNION ALL
 SELECT version_id,document_id,title,
    (CASE WHEN payment='advance' THEN '선지급 정산' ELSE '월말 정산' END)
    || CASE WHEN spent_on IS NULL THEN ' · 예정일 기준' ELSE '' END,
    extract(epoch FROM ((CASE WHEN payment='advance' THEN coalesce(spent_on,planned_on)+14
    ELSE (date_trunc('month',coalesce(spent_on,planned_on)::timestamp)+interval '1 month - 1 day')::date END)::timestamp AT TIME ZONE 'Asia/Seoul'))::bigint,true,'settlement',id,version_id
 FROM unposted
 UNION ALL
 SELECT t.id,NULL,t.title,CASE WHEN t.backup_id=$3 THEN '부담당' WHEN t.minutes THEN '회의에서 맡은 일' ELSE '할 일' END,
    extract(epoch FROM (t.due_on::timestamp AT TIME ZONE 'Asia/Seoul'))::bigint,true,'task',NULL,t.record_id
 FROM work_items t
 WHERE t.org_id=$1 AND t.term_id=$2 AND $3 IN (t.owner_id,t.backup_id) AND t.completed_at IS NULL
)
SELECT jsonb_build_object('id',kind||'-'||id,'title',title,'label',label,'document_id',document_id,
    'expense_id',expense_id,'record_id',record_id,'start',instant,'all_day',all_day) FROM due ORDER BY instant,id,kind

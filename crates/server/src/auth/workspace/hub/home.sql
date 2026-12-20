WITH today AS (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date d),
pending AS (
 SELECT v.document_id id,v.title,n.recipient,r.requested_at FROM notifications n
 JOIN approval_rounds r USING(version_id,round)
 JOIN document_versions v ON v.id=n.version_id
 WHERE n.org_id=$1 AND n.term_id=$2 AND n.kind='requested' AND n.resolved_at IS NULL
), mine AS (
 SELECT coalesce(f.status,'Draft') status,count(*) n
 FROM document_versions v LEFT JOIN official_records f ON f.id=v.id
 WHERE v.org_id=$1 AND v.term_id=$2 AND v.created_by=$3 AND NOT EXISTS
 (SELECT FROM document_versions w WHERE w.document_id=v.document_id AND w.number>v.number)
 GROUP BY 1
), budgets_by_department AS (
 SELECT d.name,sum(b.allocated) allocated,sum(b.spent) spent,sum(b.reserved) reserved
 FROM budget_positions b JOIN departments d ON d.id=b.department_id
 WHERE b.org_id=$1 AND b.term_id=$2 AND ($4 OR b.department_id=$5) GROUP BY d.id
), unposted AS (
 SELECT x.id,x.payment,x.planned_on,v.created_by FROM expense_requests x
 JOIN document_versions v ON v.id=x.version_id JOIN budget_reservations h ON h.expense_id=x.id
 WHERE x.org_id=$1 AND x.term_id=$2 AND ($4 OR v.created_by=$3)
 AND NOT EXISTS(SELECT FROM journal_entries j WHERE j.expense_id=x.id)
), evidence AS (
 SELECT count(*) FILTER(WHERE planned_on+3<=(SELECT d+1 FROM today)
 AND NOT EXISTS(SELECT FROM receipt_state r WHERE r.expense_id=x.id AND r.status NOT IN ('Excluded','Mismatch'))) photos,
 (SELECT count(*) FROM receipt_state WHERE org_id=$1 AND term_id=$2 AND ($6 OR spender=$3)
 AND status='Submitted' AND NOT electronic) originals,count(*) total
 FROM unposted x WHERE $6 OR created_by=$3
)
SELECT jsonb_build_object(
 'count',(SELECT count(*) FROM pending WHERE recipient=$3),
 'pending',(SELECT jsonb_agg(p) FROM (SELECT id,title FROM pending WHERE recipient=$3 ORDER BY requested_at,id LIMIT 3) p),
 'documents',(SELECT jsonb_object_agg(status,n) FROM mine),
 'tasks',(SELECT jsonb_agg(t) FROM (SELECT id,title,due_on due,due_on-d days FROM work_items,today
    WHERE org_id=$1 AND term_id=$2 AND owner_id=$3 AND completed_at IS NULL ORDER BY due_on,id LIMIT 5) t),
 'budgets',(SELECT jsonb_agg(b ORDER BY b.name) FROM budgets_by_department b),
 'evidence',(SELECT to_jsonb(e) FROM evidence e WHERE $6 OR total+originals>0),
 'bank',CASE WHEN $4 THEN jsonb_build_object(
    'balance',(SELECT balance FROM ledger_amounts WHERE org_id=$1 ORDER BY entry_date DESC,seq DESC LIMIT 1),
    'checked',(SELECT max(updated_at AT TIME ZONE 'Asia/Seoul')::date FROM bank_results WHERE org_id=$1 AND term_id=$2)) END,
 'warnings',CASE WHEN $4 THEN jsonb_build_object(
    'advance',(SELECT count(*) FROM unposted WHERE payment='advance'),
    'late',(SELECT count(DISTINCT id) FROM pending WHERE requested_at<=extract(epoch FROM now())-259200),
    'delegations',(SELECT count(*) FROM delegations WHERE org_id=$1 AND term_id=$2 AND entry->>'status'='Active')) END
)

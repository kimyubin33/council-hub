SELECT jsonb_build_object('id',t.id,'title',t.title,
    'owner',u.name,'mine',owner_id=$3,'backup',b.name,'alternate',backup_id=$3,
    'owner_id',owner_id,'backup_id',backup_id,'weight',weight,'due',due_on,
    'days',due_on-(now() AT TIME ZONE 'Asia/Seoul')::date,'minutes',minutes,
    'handoff',handoff,'reason',reason,'stage',stage,'minutes_id',minutes_id,
    'record_id',t.record_id,'source',r.title,'revision',revision,'done',completed_at IS NOT NULL,
    'past',coalesce(completed_at<=now()-interval '24 hours',false))
FROM work_items t JOIN users u ON u.id=t.owner_id LEFT JOIN users b ON b.id=t.backup_id
JOIN work_stages($1,$2) s ON s.task=t.id
LEFT JOIN official_records r ON r.id=t.record_id AND r.org_id=t.org_id AND r.term_id=t.term_id
WHERE t.org_id=$1 AND t.term_id=$2 AND (owner_id=$3 OR backup_id=$3
    OR ($4 AND (handoff='declined' OR stage>=2)))
ORDER BY due_on,t.id

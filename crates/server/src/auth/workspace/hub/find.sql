-- Permission boundaries are applied before ranking. Never infer chat access
-- from an official document or an event's list of attendees.
WITH items(kind,id,title,author,department,room_id,instant,content,number) AS (
 SELECT 'record',f.id,f.title,coalesce(v.created_by,r.created_by),f.department,NULL::uuid,NULL::bigint,f.body,NULL::text
 FROM official_records f LEFT JOIN record_versions r ON r.id=f.id LEFT JOIN document_versions v ON v.id=f.id
 WHERE f.org_id=$1 AND f.term_id=$2
 UNION ALL
 SELECT 'decision',c.id,c.title,c.author,d.name,c.room_id,NULL,
   concat_ws(' ',c.body,(SELECT string_agg(a.payload#>>'{}',' ') FROM council_actions a WHERE a.item=c.id AND a.kind='correct')),NULL
 FROM council_cases c JOIN rooms r ON r.id=c.room_id LEFT JOIN departments d ON d.id=r.department_id
 WHERE $7 AND c.kind='decision' AND c.org_id=$1 AND c.term_id=$2 AND c.room_id=ANY($4)
 UNION ALL
 SELECT 'file',f.id,f.name,f.created_by,d.name,f.room_id,NULL,'',NULL FROM files f
 JOIN rooms r ON r.id=f.room_id LEFT JOIN departments d ON d.id=r.department_id
 WHERE f.org_id=$1 AND f.term_id=$2 AND f.room_id=ANY($4) AND f.deleted_at IS NULL
 UNION ALL
 SELECT 'chat',m.id,left(v.body,120),m.created_by,d.name,m.room_id,NULL,v.body,NULL FROM messages m
 JOIN rooms r ON r.id=m.room_id LEFT JOIN departments d ON d.id=r.department_id
 JOIN LATERAL (SELECT body,deleted FROM message_versions WHERE message_id=m.id ORDER BY version DESC LIMIT 1) v ON true
 WHERE m.org_id=$1 AND m.term_id=$2 AND m.room_id=ANY($4) AND NOT v.deleted
 UNION ALL
 SELECT 'event',e.id,e.details->>'title',e.created_by,d.name,e.room_id,(e.details->>'start')::bigint,
 concat_ws(' ',e.details->>'location',e.details->>'description'),NULL FROM events e
 LEFT JOIN rooms r ON r.id=e.room_id LEFT JOIN departments d ON d.id=r.department_id
 WHERE $7 AND e.org_id=$1 AND e.term_id=$2 AND NOT e.deleted
 AND ((e.room_id IS NULL AND e.created_by=$3) OR e.room_id=ANY($4))
 UNION ALL
 SELECT 'expense',x.id,v.title,v.created_by,d.name,NULL,NULL,x.purpose,
 (SELECT string_agg(number,' ' ORDER BY number) FROM receipt_state WHERE expense_id=x.id)
 FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
 JOIN departments d ON d.id=x.department_id JOIN budget_reservations h ON h.expense_id=x.id
 WHERE x.org_id=$1 AND x.term_id=$2 AND ($8 OR v.created_by=$3)
), matches AS (
 SELECT i.*,u.name,row_number() OVER(PARTITION BY kind ORDER BY i.id DESC) pos
 FROM items i LEFT JOIN users u ON u.id=i.author
 WHERE ($5<>'decision' OR i.kind='decision' OR (i.kind='record' AND EXISTS(SELECT FROM official_records f WHERE f.id=i.id AND f.kind='minutes')))
 AND strpos(lower(CASE $5 WHEN 'person' THEN u.name WHEN 'department' THEN i.department
 WHEN 'receipt' THEN i.number ELSE concat_ws(' ',title,content,number) END),lower($6))>0
)
SELECT jsonb_strip_nulls(jsonb_build_object('kind',kind,'id',id,'title',title,
 'name',name,'department',department,'room_id',room_id,'start',instant,'number',number,
 'record_kind',CASE WHEN kind='record' THEN (SELECT f.kind FROM official_records f WHERE f.id=matches.id) END))
FROM matches WHERE pos<=15 ORDER BY kind,pos

SELECT jsonb_build_object('id',c.id,'room',c.room_id,'room_name',r.name,'kind',c.kind,'title',c.title,'body',c.body,
 'name',u.name,'mine',c.author=$3,'created',to_char(c.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
 'facilitator',f.name,'manage',c.facilitator=$3,'due',to_char(c.due_at AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI'),
 'expired',now()>=c.due_at,'late',coalesce(c.result_at,now())>=c.due_at,
 'organize_by',to_char((c.due_at+interval '24 hours') AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI'),
 'organize_late',coalesce(c.choices,now())>=c.due_at+interval '24 hours',
 'missing',CASE WHEN c.kind='joint' THEN (SELECT jsonb_agg(p.name ORDER BY p.name) FROM current_memberships m
    JOIN users p ON p.id=m.user_id WHERE m.term_id=c.term_id AND m.role NOT IN ('ADMIN','AUDITOR')
    AND NOT EXISTS(SELECT FROM council_actions a WHERE a.item=c.id AND a.kind='comment' AND a.author=p.id)) END,
 'report_date',to_char(c.report_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),'recipient',c.recipient,
 'occurred',c.report_at<=now(),'solo',c.solo,'reporter',c.executive=$3 OR c.leader=$3,
 'reporters',concat_ws(' · ',e.name,l.name),'confirmed',c.confirmed,
 'solo_month',CASE WHEN c.solo THEN (SELECT count(*) FROM council_cases s WHERE s.org_id=c.org_id AND s.term_id=c.term_id
   AND s.solo AND s.author=c.author AND date_trunc('month',s.report_at AT TIME ZONE 'Asia/Seoul')=date_trunc('month',c.report_at AT TIME ZONE 'Asia/Seoul')) END,
 'amount',c.amount,'agreed',c.agreed IS NOT NULL,'can_agree',c.office<>$5 AND c.author<>$3,
 'yes',c.yes,'voted',c.voted,'requests',c.requests,
 'candidates',CASE WHEN c.kind='special' AND c.required_at IS NOT NULL THEN
    (SELECT jsonb_agg(to_char((c.required_at AT TIME ZONE 'Asia/Seoul')+interval '1 day'*n,'MM-DD HH24:MI') ORDER BY n)
      FROM generate_series(1,3) n) END,
 'call_late',coalesce(c.started_at,now())>c.required_at+interval '72 hours',
 'meeting',c.meeting_title,'phase',c.phase,'position',c.position,
 'outcome',CASE WHEN c.phase IN ('draft','review','done') THEN (
    SELECT jsonb_build_object('options',v.options,'counts',v.counts,'decision',v.decision,
      'attendance',(SELECT count(*) FROM meeting_members mm WHERE mm.meeting_id=v.meeting_id AND mm.attended))
    FROM votes v WHERE v.meeting_id=c.meeting_id AND v.position=c.position AND v.closes_at<=now()
    ORDER BY v.opened_at DESC LIMIT 1) END,
 'actions',(SELECT jsonb_agg(jsonb_build_object('name',p.name,'me',a.author=$3,'kind',a.kind,'value',a.payload,
     'at',to_char(a.created_at AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI')) ORDER BY a.created_at,a.id)
   FROM council_actions a JOIN users p ON p.id=a.author WHERE a.item=c.id AND (a.kind<>'ballot' OR a.author=$3)))
FROM council_state c JOIN rooms r ON r.id=c.room_id JOIN users u ON u.id=c.author
LEFT JOIN users f ON f.id=c.facilitator LEFT JOIN users e ON e.id=c.executive LEFT JOIN users l ON l.id=c.leader
WHERE c.org_id=$1 AND c.term_id=$2 AND c.room_id=ANY($4)
  AND (c.kind<>'emergency' OR c.agreed IS NOT NULL OR $5 IN ('PRESIDENT','VICE_PRESIDENT'))
ORDER BY c.created_at DESC,c.id

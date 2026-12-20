SELECT jsonb_build_object(
 'joint',count(*) FILTER(WHERE c.kind='joint' AND c.meeting_id IS NULL),
 'mine',count(*) FILTER(WHERE c.kind='joint' AND now()<c.due_at AND NOT EXISTS(SELECT FROM council_actions a WHERE a.item=c.id AND a.kind='comment' AND a.author=$3)),
 'reports',count(*) FILTER(WHERE c.kind='report' AND NOT solo AND c.confirmed<2),
 'overdue',count(*) FILTER(WHERE c.kind='report' AND c.result_at IS NULL AND now()>=c.due_at),
 'urgent',count(*) FILTER(WHERE c.kind='emergency' AND coalesce(c.phase,'') NOT IN ('draft','review','done')
      AND (c.due_at>now() OR ($5 AND c.agreed IS NULL))),
 'requests',count(*) FILTER(WHERE c.requests>=4 AND coalesce(c.phase,'') NOT IN ('draft','review','done')))
 FROM council_state c WHERE c.org_id=$1 AND c.term_id=$2 AND c.room_id=ANY($4)

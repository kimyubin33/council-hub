SELECT jsonb_build_object('id',s.id,'article',s.article,'title',s.title,'author',u.name,'reason',s.reason,'status',s.status,
    'previous',s.previous,'proposed',s.proposed,'changes',s.changes,'meeting',s.meeting_id,'edition',s.edition,'hash',s.sha256,
    'created',to_char(s.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
    'published',to_char(s.published_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
    'ready',to_char(s.ready_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
    'effective',to_char(s.effective_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
    'decided',to_char(s.decided_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
    'counts',v.counts,'names',(SELECT string_agg(p.name||' · '||v.options[b.selection+1],', ' ORDER BY p.name)
     FROM vote_participation b JOIN meeting_members p USING(meeting_id,user_id) WHERE b.vote_id=v.id AND NOT b.secret),
    'signers',(SELECT string_agg(a.name||' '||CASE seat WHEN 'LEAD' THEN '부장' WHEN 'PRESIDENT' THEN '학회장' ELSE '부학회장' END,', ' ORDER BY signed_at)
       FROM rule_sponsors x JOIN users a ON a.id=x.author WHERE motion=s.id),
    'sign',s.status='sign' AND NOT EXISTS(SELECT FROM rule_sponsors x WHERE motion=s.id AND (author=$3 OR (seat=$4 AND seat<>'LEAD'))),
    'withdraw',s.author=$3 AND s.status IN ('sign','notice','ready'))
FROM rule_state s JOIN users u ON u.id=s.author LEFT JOIN votes v ON v.id=s.vote_id
WHERE s.org_id=$1 AND (s.term_id=$2 OR s.result='passed')
ORDER BY s.result IS NULL DESC,s.edition DESC NULLS LAST,s.created_at DESC

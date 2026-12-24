WITH ai_warning AS (
 SELECT to_char(statement_timestamp() AT TIME ZONE 'Asia/Seoul','YYYY-MM') AS month,
        l.organisation, coalesce(sum(m.spent),0) AS total,
        count(*) FILTER (WHERE l.personal > 0 AND m.spent::numeric*5 >= l.personal*4) AS members
 FROM ai_limits($1) l JOIN ai_month($1,statement_timestamp()) m ON true
 WHERE ($4 OR $5) AND l.enabled
 GROUP BY l.organisation
), notices AS (
 SELECT 'task-'||id||'-'||revision||'-'||stage AS key,'deadline' AS kind,title,
    due_on::text||' · '||CASE
      WHEN handoff='requested' THEN '넘김 요청 도착'
      WHEN handoff='declined' THEN '넘김 보류 · 재배정 협의'
      WHEN stage=4 THEN '4단계 · 직무 조정 안건'
      WHEN stage=3 THEN '3단계 · 재배정 논의'
      WHEN stage=2 THEN '2단계 · 다음 회의에서 설명'
      WHEN stage=1 THEN '1단계 · 기한 초과'
      ELSE '내 할 일' END AS info,NULL::uuid AS expense
 FROM work_items w JOIN work_stages($1,$2) s ON w.id=s.task
 WHERE org_id=$1 AND term_id=$2 AND completed_at IS NULL AND (
    (handoff='requested' AND backup_id=$3) OR
    (handoff='declined' AND ($5 OR owner_id=$3)) OR
    (stage>=2 AND $5) OR
    (stage>=1 AND backup_id=$3) OR
    (handoff IS NULL AND owner_id=$3 AND due_on<=(now() AT TIME ZONE 'Asia/Seoul')::date+1))
 UNION ALL
 SELECT 'ai-org-'||month,'ai','학생회 AI 월 한도 80% 도달',
        month||' · '||total||'원 사용 / '||organisation||'원',NULL
 FROM ai_warning WHERE organisation>0 AND total*5 >= organisation*4
 UNION ALL
 SELECT 'ai-personal-'||month||'-'||members,'ai','개인 AI 월 한도 80% 도달',
        month||' · 개인별 월 한도의 80% 이상을 사용한 구성원 '||members||'명',NULL
 FROM ai_warning WHERE members>0
 UNION ALL
 SELECT 'rules-'||id||'-'||status,'rules',title,CASE status WHEN 'sign' THEN '공동 발의 서명 모집' WHEN 'notice' THEN '규율 개정 공고'
    WHEN 'ready' THEN '다음 전체 광장 회의에서 표결' ELSE '회의에 상정되었습니다' END,NULL
 FROM rule_state WHERE org_id=$1 AND term_id=$2 AND result IS NULL
 UNION ALL
 SELECT 'case-'||c.kind||'-'||c.id||'-'||n.event,'council',n.title,c.title,NULL
 FROM council_state c JOIN rooms r ON r.id=c.room_id AND r.kind='plaza'
 CROSS JOIN LATERAL (VALUES
   ('comment','공동 과제 의견 요청',c.kind='joint' AND now()<c.due_at AND NOT EXISTS(SELECT FROM council_actions WHERE item=c.id AND kind='comment' AND author=$3)),
   ('options','공동 과제 선택지 정리',c.kind='joint' AND now()>=c.due_at AND c.facilitator=$3 AND c.choices IS NULL),
   ('report','외부 보고 결과 기한 초과',c.kind='report' AND c.result_at IS NULL AND now()>=c.due_at AND ($5 OR $3=c.leader)),
   ('confirm','외부 보고 결과 확인 요청',c.kind='report' AND c.result_at IS NOT NULL AND NOT c.solo AND $3 IN(c.executive,c.leader)
       AND NOT EXISTS(SELECT FROM council_actions WHERE item=c.id AND kind='confirm' AND author=$3)),
   ('agree','긴급 조치 공동 동의 요청',c.kind='emergency' AND c.agreed IS NULL AND $5 AND c.author<>$3),
   ('urgent','긴급 조치 공지와 승인 표결',c.agreed IS NOT NULL AND c.due_at>now() AND coalesce(c.phase,'') NOT IN ('draft','review','done')),
   ('expired','긴급 조치 효력 상실',c.agreed IS NOT NULL AND c.due_at<=now() AND c.yes<6 AND coalesce(c.phase,'') NOT IN ('draft','review','done')),
   ('resolved','재논의 표결 결과 확인',c.kind IN ('decision','emergency') AND c.phase IN ('draft','review','done')),
   ('call','임시 회의 소집 요청',c.kind='special' AND c.requests>=4 AND c.started_at IS NULL),
   ('reopen','재논의 중 · 되돌릴 수 없는 실행 보류',c.kind IN ('decision','emergency') AND c.requests>=4 AND coalesce(c.phase,'') NOT IN ('draft','review','done'))
 ) n(event,title,ok)
 WHERE c.org_id=$1 AND c.term_id=$2 AND n.ok
 UNION ALL
 SELECT 'original-'||id,'original','원본 확인 대기',number,expense_id FROM receipt_state
 WHERE org_id=$1 AND term_id=$2 AND status='Submitted' AND NOT electronic AND ($4 OR spender=$3)
 UNION ALL
 SELECT 'photo-'||x.id,'deadline','증빙 촬영 기한',v.title,x.id
 FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
 JOIN budget_reservations h ON h.expense_id=x.id
 WHERE x.org_id=$1 AND x.term_id=$2 AND (v.created_by=$3 OR $4)
 AND x.planned_on+3<=(now() AT TIME ZONE 'Asia/Seoul')::date+1
 AND NOT EXISTS(SELECT FROM receipt_state WHERE expense_id=x.id AND status NOT IN ('Excluded','Mismatch'))
 AND NOT EXISTS(SELECT FROM journal_entries j WHERE j.expense_id=x.id)
 UNION ALL
 SELECT 'settlement-'||x.id||'-'||due.day,'deadline',
    CASE WHEN x.payment='advance' THEN '선지급 정산 기한' ELSE '월말 정산 기한' END,
    to_char(due.day,'MM-DD')||' · '||v.title,x.id
 FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
 JOIN budget_reservations h ON h.expense_id=x.id
 LEFT JOIN LATERAL (SELECT min(spent_on) spent_on FROM receipt_state
    WHERE expense_id=x.id AND status NOT IN ('Excluded','Mismatch')) r ON true
 CROSS JOIN LATERAL (SELECT CASE WHEN x.payment='advance' THEN coalesce(r.spent_on,x.planned_on)+14
    ELSE (date_trunc('month',coalesce(r.spent_on,x.planned_on)::timestamp)+interval '1 month - 1 day')::date END AS day) due
 WHERE x.org_id=$1 AND x.term_id=$2 AND (v.created_by=$3 OR $4)
 AND due.day<=(now() AT TIME ZONE 'Asia/Seoul')::date+1
 AND NOT EXISTS(SELECT FROM journal_entries e WHERE e.expense_id=x.id)
 UNION ALL
 SELECT 'delegation-'||l.id,'delegation',CASE WHEN l.action='DELEGATION_STARTED' THEN '결재 대행 시작' ELSE '결재 대행 종료' END,
    to_char(l.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI')||' · '||u.name||' → '||p.name,NULL
 FROM audit_log l JOIN delegations d ON d.id=l.target_id AND d.org_id=l.org_id AND d.term_id=l.term_id
 JOIN users u ON u.id=d.absent JOIN users p ON p.id=d.delegate
 WHERE l.org_id=$1 AND l.term_id=$2 AND l.action IN ('DELEGATION_STARTED','DELEGATION_ENDED')
 AND ($5 OR $4 OR $3 IN(d.delegate,d.absent))
 UNION ALL
 SELECT 'join-'||j.id||'-'||j.version,'join',
   CASE j.state WHEN 'pending' THEN '새 가입 신청' WHEN 'approved' THEN '가입 승인 완료' ELSE '가입 신청 반려' END,
   j.department_name||' · '||to_char(coalesce(j.resolved_at,j.submitted_at) AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI'),NULL
 FROM join_requests j
 WHERE $5 AND j.org_id=$1 AND j.term_id=$2 AND
   ((j.state='pending' AND j.expires_at>clock_timestamp()) OR j.state IN ('approved','rejected'))
 AND EXISTS(SELECT FROM current_google_officers o WHERE o.org_id=$1 AND o.term_id=$2 AND o.user_id=$3)
)
SELECT to_jsonb(n)||jsonb_build_object('read',r.notice IS NOT NULL)
FROM notices n LEFT JOIN work_notice_reads r ON r.org_id=$1 AND r.term_id=$2 AND r.user_id=$3 AND r.notice=n.key
ORDER BY r.notice IS NOT NULL,n.key DESC

WITH today AS (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date AS d),
last_meeting AS (
 SELECT record_id FROM meetings WHERE org_id=$1 AND term_id=$2 AND phase='done' AND regular_on IS NOT NULL
 ORDER BY regular_on DESC LIMIT 1
), progress AS (
 SELECT count(*) AS total,count(completed_at) AS done FROM work_items
 WHERE org_id=$1 AND term_id=$2 AND record_id=(SELECT record_id FROM last_meeting)
), late AS (
 SELECT s.stage,u.name,count(*) AS n FROM work_stages($1,$2) s
 JOIN work_items w ON w.id=s.task JOIN users u ON u.id=w.owner_id
 WHERE s.stage>0 GROUP BY s.stage,u.id
), money AS (
 SELECT coalesce(sum(income),0) AS income,coalesce(sum(expense),0) AS expense
 FROM ledger_amounts l,today WHERE l.org_id=$1 AND l.entry_date BETWEEN d-13 AND d
), budget AS (
 SELECT coalesce(round(sum(spent)*100.0/nullif(sum(allocated),0),1)::text||'%','확정 예산 없음') rate
 FROM budget_positions WHERE org_id=$1 AND term_id=$2
), proofs AS (
 SELECT count(*) AS n FROM receipt_state WHERE org_id=$1 AND term_id=$2 AND status='Submitted' AND NOT electronic
), solo AS (
 SELECT u.name,count(*) n,to_char(c.report_at AT TIME ZONE 'Asia/Seoul','YYYY-MM') mon
 FROM council_cases c JOIN users u ON u.id=c.author,today
 WHERE c.org_id=$1 AND c.term_id=$2 AND c.solo
 GROUP BY u.id,mon HAVING count(*)>2 AND max((c.report_at AT TIME ZONE 'Asia/Seoul')::date)>=max(d)-13
), reports AS (
 SELECT title FROM official_records,today WHERE org_id=$1 AND term_id=$2 AND kind='report' AND status='Reported'
 AND (published_at AT TIME ZONE 'Asia/Seoul')::date BETWEEN d-13 AND d ORDER BY published_at DESC LIMIT 15
)
SELECT ARRAY[
 format('지난 정기 회의에서 정한 일 %s건 중 %s건 완료',progress.total,progress.done),
 $3::text,
 coalesce((SELECT string_agg(format('%s단계 · %s %s건',stage,name,n),' / ' ORDER BY stage DESC,name) FROM late),'기한을 넘긴 일 없음'),
 format('최근 14일 수입 %s원 · 지출 %s원 / 임기 예산 집행률 %s / 원본 미확인 %s건',income,expense,rate,proofs.n),
 concat_ws(' / ',coalesce((SELECT '최근 14일 공식 보고 · '||string_agg(title,' / ') FROM reports),'최근 14일 등록된 공식 보고 없음'),
  (SELECT string_agg(format('단독 보고 사유 확인 · %s %s %s회',mon,name,n),' / ') FROM solo))
] FROM progress,money,budget,proofs

WITH rows AS (SELECT w.monday,w.regular_on,
   CASE WHEN regular_on IS NOT NULL THEN regular_on::timestamp+at_minute*interval '1 minute'
    ELSE sunday::timestamp+interval '23 hours 59 minutes' END AS local_time
 FROM council_weeks w JOIN terms t ON t.org_id=w.org_id AND t.id=w.term_id
 WHERE w.org_id=$1 AND w.term_id=$2 AND coalesce(w.regular_on,w.sunday) BETWEEN t.starts_on AND t.ends_on
), timed AS (SELECT *,extract(epoch FROM (local_time AT TIME ZONE 'Asia/Seoul'))::bigint instant FROM rows)
SELECT jsonb_build_object('id','week-'||monday,'label','학생회','weekly',true,'title',
   CASE WHEN regular_on IS NOT NULL THEN '정기 회의' ELSE '주간 점검 마감' END,'start',instant,'all_day',false)
 FROM timed WHERE instant>=$3 AND instant<$4

WITH today AS (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date d),
config AS (SELECT first_day,at_minute,every_weeks,effective,revision FROM council_schedules
    WHERE org_id=$1 AND term_id=$2 ORDER BY revision DESC LIMIT 1),
weeks AS (SELECT w.* FROM council_weeks w,today WHERE w.org_id=$1 AND w.term_id=$2 AND w.monday<=d
    ORDER BY monday DESC LIMIT 5),
people AS (SELECT c.user_id,u.name,c.department_id,c.role FROM current_memberships c JOIN users u ON u.id=c.user_id
    WHERE c.org_id=$1 AND c.term_id=$2 AND c.role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER','DEPT_LEAD') AND u.disabled_at IS NULL),
reported AS (SELECT executive,leader FROM council_cases v WHERE v.org_id=$1 AND v.term_id=$2 AND v.kind='report'
    ORDER BY report_at DESC,v.id DESC LIMIT 2),
notes AS (SELECT DISTINCT ON(monday,user_id) monday,user_id,revision,finished,planned,blocked
    FROM weekly_notes WHERE org_id=$1 AND term_id=$2 ORDER BY monday,user_id,revision DESC)
SELECT jsonb_build_object('today',d,'chair',$4::boolean,'config',(SELECT to_jsonb(c) FROM config c),
 'report_next',(SELECT other.name FROM people me JOIN people other
   ON other.department_id IS NOT DISTINCT FROM me.department_id AND other.user_id<>me.user_id
   WHERE me.user_id=$3 AND (SELECT count(*) FROM reported WHERE me.user_id IN(executive,leader))=2
   ORDER BY other.name,other.user_id LIMIT 1),
 'weeks',(SELECT jsonb_agg(to_jsonb(w)||jsonb_build_object(
    'current',d BETWEEN w.monday AND w.sunday,
    'notes',CASE WHEN w.regular_on IS NULL THEN (
       SELECT jsonb_agg(jsonb_build_object('name',p.name,'me',p.user_id=$3,
         'entry',CASE WHEN n.user_id IS NOT NULL THEN to_jsonb(n)-'user_id' END) ORDER BY p.name,p.user_id)
       FROM people p LEFT JOIN notes n ON n.user_id=p.user_id AND n.monday=w.monday
    ) END) ORDER BY monday DESC) FROM weeks w),
 'upcoming',(SELECT min(regular_on) FROM council_weeks WHERE org_id=$1 AND term_id=$2 AND regular_on>=d))
FROM today

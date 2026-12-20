-- Calculate in half units. Comparing integer products keeps the 0.5 and
-- 1.5 boundaries exact. Member order is independent of the totals.
WITH today AS (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date d),
period AS (
    SELECT e.revision,e.periods FROM work_exams e WHERE org_id=$1 AND term_id=$2 ORDER BY revision DESC LIMIT 1
), exams AS (
    SELECT unnest(periods) start_on FROM period
), members AS (
    SELECT u.id,u.name,coalesce(d.name,CASE m.role WHEN 'PRESIDENT' THEN '학회장' ELSE '부학회장' END) department,
        m.role
    FROM memberships m JOIN users u ON m.user_id=u.id LEFT JOIN departments d ON d.id=m.department_id
    WHERE m.org_id=$1 AND m.term_id=$2 AND m.revoked_at IS NULL AND u.disabled_at IS NULL
      AND m.role NOT IN ('ADMIN','AUDITOR')
), entries AS (
    SELECT p.person,p.units,t.created_on AS day,p.kind FROM work_items t
    CROSS JOIN LATERAL (VALUES(t.owner_id,2*t.weight,'owner'),(t.backup_id,t.weight,'backup')) p(person,units,kind)
    WHERE t.org_id=$1 AND t.term_id=$2
    UNION ALL
    SELECT reviewer,2,(decided_at AT TIME ZONE 'Asia/Seoul')::date,'review'
    FROM approval_steps WHERE org_id=$1 AND term_id=$2 AND decision<>'Pending' AND kind IN ('President','VicePresident')
    UNION ALL
    SELECT host,4,(ended_at AT TIME ZONE 'Asia/Seoul')::date,'host'
    FROM meetings WHERE org_id=$1 AND term_id=$2 AND phase IN ('draft','review','done')
), eligible AS (
    SELECT * FROM entries,today WHERE day BETWEEN d-27 AND d
        AND NOT EXISTS(SELECT FROM exams WHERE day BETWEEN start_on AND start_on+13)
), totals AS (
    SELECT m.id,m.name,m.department,m.role,coalesce(sum(e.units),0) units,
        coalesce(sum(e.units) FILTER(WHERE kind='owner'),0) primary_units,
        coalesce(sum(e.units) FILTER(WHERE kind='backup'),0) secondary_units,
        coalesce(sum(e.units) FILTER(WHERE kind='review'),0) review_units,
        coalesce(sum(e.units) FILTER(WHERE kind='host'),0) host_units
    FROM members m LEFT JOIN eligible e ON e.person=m.id GROUP BY m.id,m.name,m.department,m.role
), stats AS (
    SELECT count(*) n,coalesce(sum(units),0) total,
        EXISTS(SELECT FROM exams,today WHERE d BETWEEN start_on AND start_on+13) paused FROM totals
)
SELECT jsonb_build_object('from',d-27,'to',d,'revision',coalesce((SELECT revision FROM period),0),
    'periods',coalesce((SELECT to_jsonb(periods) FROM period),'[]'::jsonb),'chair',$3::boolean,
    'paused',paused,'total',total,'members',(SELECT jsonb_agg(to_jsonb(t)||jsonb_build_object(
        'unbalanced',NOT paused AND (2*units*n>3*total OR 2*units*n<total))
        ORDER BY CASE role WHEN 'PRESIDENT' THEN 0 WHEN 'VICE_PRESIDENT' THEN 1 ELSE 2 END,
        department,name,id) FROM totals t))
FROM stats,today

WITH people AS (
 SELECT c.user_id id,c.department_id,c.role,u.name FROM current_memberships c JOIN users u ON u.id=c.user_id
 WHERE c.org_id=$1 AND c.term_id=$2 AND c.role IN ('PRESIDENT','VICE_PRESIDENT','DEPT_LEAD','TREASURER')
), recent AS (
 SELECT p.*, (SELECT max(created_at) FROM council_cases s
   WHERE s.org_id=$1 AND s.term_id=$2 AND s.kind='report' AND p.id IN(s.executive,s.leader)) last_at
 FROM people p
), officer AS (SELECT * FROM recent WHERE role IN ('PRESIDENT','VICE_PRESIDENT')
 ORDER BY last_at NULLS FIRST,name,id LIMIT 1)
SELECT jsonb_build_object('id',d.id,'department',d.name,'executive',o.id,'chair_name',o.name,
 'leader',l.id,'lead_name',l.name)
FROM departments d CROSS JOIN officer o
CROSS JOIN LATERAL (SELECT * FROM recent WHERE department_id=d.id AND role IN ('TREASURER','DEPT_LEAD')
 ORDER BY last_at NULLS FIRST,name,id LIMIT 1) l
WHERE d.org_id=$1 AND d.term_id=$2 ORDER BY d.name,d.id

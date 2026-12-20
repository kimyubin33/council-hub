-- Preserve the assignment printed in signed minutes. Later changes belong to
-- the live task, with the same optimistic revision as completion and reopening.
ALTER TABLE meeting_tasks ADD COLUMN backup_id uuid,
    ADD COLUMN weight smallint CHECK(weight IN (1,2,3,5)),
    ADD CHECK((backup_id IS NULL)=(weight IS NULL) AND backup_id IS DISTINCT FROM owner_id),
    ADD FOREIGN KEY(meeting_id,backup_id) REFERENCES meeting_members(meeting_id,user_id);
-- Old rows with no substitute can still be displayed. All new direct tasks
-- require a pair, even if only one department member is currently active.
ALTER TABLE assigned_tasks ADD CONSTRAINT assigned_pair CHECK(backup_id IS NOT NULL) NOT VALID;

CREATE TABLE work_changes (
    id uuid NOT NULL REFERENCES task_progress(id),
    revision integer NOT NULL CHECK(revision>1),
    actor uuid NOT NULL REFERENCES users(id),
    operation text NOT NULL CHECK(operation IN ('request','accept','decline','cancel','reassign','weight')),
    owner_id uuid NOT NULL REFERENCES users(id),
    backup_id uuid NOT NULL REFERENCES users(id) CHECK(backup_id<>owner_id),
    weight smallint NOT NULL CHECK(weight IN (1,2,3,5)),
    due_on date NOT NULL,
    handoff text CHECK(handoff IN ('requested','declined')),
    reason text CHECK(length(btrim(reason)) BETWEEN 1 AND 160),
    prev_owner uuid REFERENCES users(id),
    prev_second date,
    minutes_id uuid REFERENCES record_versions(id),
    changed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(id,revision),
    CHECK ((handoff IS NULL)=(reason IS NULL)),
    CHECK ((prev_owner IS NOT NULL)=(operation='reassign')),
    CHECK (prev_second IS NULL OR (operation='reassign' AND minutes_id IS NOT NULL))
);
CREATE TABLE work_exams (
    org_id uuid NOT NULL, term_id uuid NOT NULL,
    revision int NOT NULL CHECK(revision>0),
    periods date[] NOT NULL CHECK(cardinality(periods)<=4),
    actor uuid NOT NULL REFERENCES users(id),
    PRIMARY KEY(org_id,term_id,revision),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id)
);

CREATE OR REPLACE VIEW work_items WITH (security_invoker=true) AS
SELECT t.id,t.org_id,t.term_id,coalesce(c.owner_id,t.owner_id) owner_id,
    coalesce(c.backup_id,t.backup_id) backup_id,coalesce(c.weight,t.weight) weight,
    t.title,coalesce(c.due_on,t.due_on) due_on,t.record_id,t.minutes,coalesce(p.revision,1) revision,p.completed_at,
    c.handoff,c.reason,(uuid_extract_timestamp(t.id) AT TIME ZONE 'Asia/Seoul')::date created_on,
    c.minutes_id
FROM (
    SELECT id,org_id,term_id,owner_id,backup_id,weight,title,due_on,record_id,false AS minutes FROM assigned_tasks
    UNION ALL
    SELECT t.id,m.org_id,m.term_id,t.owner_id,t.backup_id,t.weight,t.title,t.due_on,t.record_id,true
    FROM meeting_tasks t JOIN meetings m ON m.id=t.meeting_id AND m.record_id=t.record_id WHERE m.phase='done'
) t LEFT JOIN task_progress p USING(id)
LEFT JOIN LATERAL (SELECT * FROM work_changes WHERE id=t.id ORDER BY revision DESC LIMIT 1) c ON true;

-- Seoul due dates include the whole day. The first overdue instant is
-- midnight of the following day. Count completed and reassigned cases too.
CREATE FUNCTION work_stages(organization uuid,term uuid) RETURNS TABLE(
    task uuid, stage int, second_on date, third_on date
) LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
WITH items AS (
    SELECT id,owner_id,due_on,handoff,completed_at,
        (coalesce(completed_at,now()) AT TIME ZONE 'Asia/Seoul')::date AS as_of
    FROM work_items WHERE org_id=organization AND term_id=term
), seconds AS (
    SELECT id,owner_id,due_on+4 AS day,as_of,0 rev FROM items
    WHERE handoff IS NULL AND as_of>=due_on+4
    UNION ALL
    SELECT c.id,c.prev_owner,c.prev_second,(c.changed_at AT TIME ZONE 'Asia/Seoul')::date,c.revision
    FROM work_changes c JOIN items i USING(id) WHERE c.prev_second IS NOT NULL
), ranked AS (
    SELECT *,lag(day,2) OVER(PARTITION BY owner_id ORDER BY day,id,rev) earlier FROM seconds
), thirds AS (
    SELECT *,CASE WHEN day-earlier<28 THEN day WHEN as_of>=day+4 THEN day+4 END AS reached
    FROM ranked
), counted AS (
    SELECT *,row_number() OVER(PARTITION BY owner_id,
        date_trunc('year',reached - interval '2 months'),extract(month FROM reached) BETWEEN 3 AND 8
        ORDER BY reached,id,rev) n
    FROM thirds
)
SELECT i.id,CASE WHEN i.completed_at IS NOT NULL OR i.handoff IS NOT NULL THEN 0
    WHEN c.reached IS NOT NULL AND c.n>=3 THEN 4 WHEN c.reached IS NOT NULL THEN 3
    WHEN c.day IS NOT NULL THEN 2 WHEN i.as_of>i.due_on THEN 1 ELSE 0 END,
    c.day,c.reached
FROM items i LEFT JOIN counted c ON i.id=c.id AND c.rev=0
$$;

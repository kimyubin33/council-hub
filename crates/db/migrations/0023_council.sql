-- Source records and attributed actions are append-only. Keep private room
-- decisions out of official_records, including their source text and edits.
CREATE TABLE council_cases (
 id uuid PRIMARY KEY DEFAULT uuidv7(),
 org_id uuid NOT NULL, term_id uuid NOT NULL, room_id uuid NOT NULL,
 kind text NOT NULL CHECK(kind IN ('decision','joint','report','special','emergency')),
 title text NOT NULL CHECK(length(btrim(title)) BETWEEN 1 AND 120),
 body text NOT NULL CHECK(length(btrim(body)) BETWEEN 1 AND 8000),
 author uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 source_id uuid UNIQUE REFERENCES messages(id), source_version int,
 facilitator uuid REFERENCES users(id),
 recipient text, report_at timestamptz, department_id uuid REFERENCES departments(id),
 executive uuid REFERENCES users(id), leader uuid REFERENCES users(id), solo boolean NOT NULL DEFAULT false,
 amount int CHECK(amount BETWEEN 0 AND 100000), office text CHECK(office IN ('PRESIDENT','VICE_PRESIDENT')),
 FOREIGN KEY(org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
 FOREIGN KEY(org_id,author) REFERENCES users(org_id,id),
 CHECK((source_id IS NULL)=(source_version IS NULL)),
 CHECK((kind='joint')=(facilitator IS NOT NULL)),
 CHECK((kind='emergency')=(amount IS NOT NULL AND office IS NOT NULL)),
 CHECK(kind<>'report' OR (report_at IS NOT NULL AND recipient IS NOT NULL AND
  ((solo AND num_nonnulls(executive,leader)=1) OR (NOT solo AND executive<>leader AND num_nonnulls(executive,leader)=2))))
);
CREATE INDEX council_cases_term ON council_cases(org_id,term_id,kind,created_at DESC);
CREATE TABLE council_actions (
 id uuid PRIMARY KEY DEFAULT uuidv7(), item uuid NOT NULL REFERENCES council_cases(id),
 kind text NOT NULL CHECK(kind IN ('comment','options','result','confirm','agree','ballot','request','correct')),
 author uuid NOT NULL REFERENCES users(id), payload jsonb NOT NULL,
 created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE UNIQUE INDEX council_once ON council_actions(item,kind,author) WHERE kind<>'correct';
CREATE UNIQUE INDEX council_single ON council_actions(item,kind) WHERE kind IN ('options','result','agree');
CREATE INDEX council_timeline ON council_actions(item,kind,created_at);
CREATE TABLE council_agenda (
 meeting_id uuid NOT NULL REFERENCES meetings(id), position int NOT NULL CHECK(position BETWEEN 1 AND 20),
 item uuid NOT NULL REFERENCES council_cases(id), PRIMARY KEY(meeting_id,position), UNIQUE(meeting_id,item)
);
CREATE INDEX council_link ON council_agenda(item);
CREATE VIEW council_state WITH (security_invoker=true) AS
 SELECT c.*,a.agreed,a.choices,a.result_at,a.confirmed,a.requests,a.voted,a.yes,
   (SELECT created_at FROM council_actions WHERE item=c.id AND kind='request' ORDER BY created_at,id OFFSET 3 LIMIT 1) AS required_at,
   CASE WHEN c.kind='joint' THEN c.created_at+interval '48 hours'
        WHEN c.kind='report' AND c.solo THEN (date_trunc('day',c.report_at AT TIME ZONE 'Asia/Seoul')+interval '1 day') AT TIME ZONE 'Asia/Seoul'
        WHEN c.kind='report' THEN c.report_at+interval '24 hours'
        WHEN c.kind='emergency' THEN a.agreed+interval '72 hours' END AS due_at,
   linked.meeting_id,linked.position,linked.phase,linked.meeting_title,linked.started_at
 FROM council_cases c
 CROSS JOIN LATERAL (SELECT max(created_at) FILTER(WHERE kind='agree') agreed,
   max(created_at) FILTER(WHERE kind='options') choices,max(created_at) FILTER(WHERE kind='result') result_at,
   count(*) FILTER(WHERE kind='confirm') confirmed,count(*) FILTER(WHERE kind='request') requests,
   count(*) FILTER(WHERE kind='ballot') voted,count(*) FILTER(WHERE kind='ballot' AND payload='true'::jsonb) yes
   FROM council_actions WHERE item=c.id) a
 LEFT JOIN LATERAL (SELECT l.meeting_id,l.position,m.phase,m.title meeting_title,m.started_at
   FROM council_agenda l JOIN meetings m ON m.id=l.meeting_id WHERE l.item=c.id AND m.phase<>'cancelled'
   ORDER BY m.created_at DESC LIMIT 1) linked ON true;
CREATE TRIGGER council_cases_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON council_cases
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER council_actions_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON council_actions
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER council_agenda_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON council_agenda
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

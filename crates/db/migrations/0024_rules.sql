-- A motion is a single article, except for the first adoption.
CREATE TABLE rule_motions (
 id uuid PRIMARY KEY DEFAULT uuidv7(),
 org_id uuid NOT NULL, term_id uuid NOT NULL, room_id uuid NOT NULL,
 author uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 article text NOT NULL CHECK(article='adopt' OR article ~ '^(charter|bylaw|supplement)-[1-9][0-9]?$'),
 title text NOT NULL, reason text NOT NULL CHECK(length(reason) BETWEEN 1 AND 500),
 previous text NOT NULL, proposed text NOT NULL, changes jsonb NOT NULL,
 FOREIGN KEY(org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
 FOREIGN KEY(org_id,author) REFERENCES users(org_id,id),
 UNIQUE(org_id,id)
);
CREATE INDEX rule_open ON rule_motions(org_id,term_id,article);
CREATE TABLE rule_sponsors (
 motion uuid REFERENCES rule_motions(id), author uuid REFERENCES users(id),
 seat text NOT NULL CHECK(seat IN ('PRESIDENT','VICE_PRESIDENT','LEAD')),
 signed_at timestamptz NOT NULL DEFAULT clock_timestamp(), PRIMARY KEY(motion,author)
);
CREATE TABLE rule_notices (
 motion uuid PRIMARY KEY REFERENCES rule_motions(id), published_at timestamptz NOT NULL,
 ready_at timestamptz NOT NULL CHECK(ready_at>=published_at), message_id uuid UNIQUE REFERENCES messages(id)
);
CREATE TABLE rule_agenda (
 meeting_id uuid REFERENCES meetings(id), position int CHECK(position BETWEEN 1 AND 20),
 motion uuid NOT NULL REFERENCES rule_motions(id), PRIMARY KEY(meeting_id,position), UNIQUE(meeting_id,motion)
);
CREATE INDEX rule_agenda_motion ON rule_agenda(motion);
CREATE TABLE rule_results (
 motion uuid PRIMARY KEY REFERENCES rule_motions(id),
 vote_id uuid UNIQUE REFERENCES votes(id), result text NOT NULL CHECK(result IN ('passed','rejected','withdrawn')),
 decided_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 CHECK((result='withdrawn')=(vote_id IS NULL))
);
CREATE TABLE rule_versions (
 org_id uuid NOT NULL, edition int NOT NULL CHECK(edition>0), motion uuid NOT NULL UNIQUE REFERENCES rule_results(motion),
 effective_at timestamptz NOT NULL, source text NOT NULL,
 sha256 text NOT NULL CHECK(sha256=encode(sha256(convert_to(source,'UTF8')),'hex')),
 settings jsonb NOT NULL, PRIMARY KEY(org_id,edition),
 FOREIGN KEY(org_id,motion) REFERENCES rule_motions(org_id,id)
);
CREATE VIEW rule_state WITH (security_invoker=true) AS
 SELECT p.*,n.published_at,n.ready_at,l.meeting_id,l.position,r.result,r.decided_at,r.vote_id,
   v.edition,v.effective_at,v.sha256,
   CASE WHEN r.result='passed' AND v.effective_at>now() THEN 'scheduled'
        WHEN r.result IS NOT NULL THEN r.result WHEN l.meeting_id IS NOT NULL THEN 'meeting'
        WHEN n.ready_at IS NULL THEN 'sign' WHEN n.ready_at>now() THEN 'notice' ELSE 'ready' END AS status
 FROM rule_motions p LEFT JOIN rule_notices n ON n.motion=p.id
 LEFT JOIN LATERAL (SELECT a.meeting_id,a.position FROM rule_agenda a JOIN meetings m ON m.id=a.meeting_id
                    WHERE a.motion=p.id AND m.phase<>'cancelled' LIMIT 1) l ON true
 LEFT JOIN rule_results r ON r.motion=p.id LEFT JOIN rule_versions v ON v.motion=p.id;
CREATE TRIGGER retain_rule_motions BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_motions
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER retain_rule_sponsors BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_sponsors
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER retain_rule_notices BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_notices
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER retain_rule_agenda BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_agenda
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER retain_rule_results BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_results
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER retain_rule_versions BEFORE UPDATE OR DELETE OR TRUNCATE ON rule_versions
 FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

-- Keep existing deadlines and limits immutable, including across later votes.
ALTER TABLE council_cases DROP CONSTRAINT council_cases_amount_check,
 ADD COLUMN opinion_hours integer NOT NULL DEFAULT 48 CHECK(opinion_hours BETWEEN 1 AND 720),
 ADD COLUMN report_hours integer NOT NULL DEFAULT 24 CHECK(report_hours BETWEEN 1 AND 720),
 ADD COLUMN urgent_won integer NOT NULL DEFAULT 100000 CHECK(urgent_won BETWEEN 1 AND 999999999),
 ADD CHECK(amount BETWEEN 0 AND urgent_won);
CREATE OR REPLACE VIEW council_state WITH (security_invoker=true) AS
 SELECT c.id,c.org_id,c.term_id,c.room_id,c.kind,c.title,c.body,c.author,c.created_at,c.source_id,c.source_version,
   c.facilitator,c.recipient,c.report_at,c.department_id,c.executive,c.leader,c.solo,c.amount,c.office,a.agreed,a.choices,a.result_at,a.confirmed,a.requests,a.voted,a.yes,
   (SELECT created_at FROM council_actions WHERE item=c.id AND kind='request' ORDER BY created_at,id OFFSET 3 LIMIT 1) AS required_at,
   CASE WHEN c.kind='joint' THEN c.created_at+make_interval(hours=>c.opinion_hours)
        WHEN c.kind='report' AND c.solo THEN (date_trunc('day',c.report_at AT TIME ZONE 'Asia/Seoul')+interval '1 day') AT TIME ZONE 'Asia/Seoul'
        WHEN c.kind='report' THEN c.report_at+make_interval(hours=>c.report_hours)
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

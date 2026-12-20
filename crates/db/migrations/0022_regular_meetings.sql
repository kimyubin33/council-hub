-- Immutable schedules. A revision starts on a Monday in Seoul; changing the
-- cadence does not rewrite completed check-ins or the week in progress.
CREATE TABLE council_schedules (
 org_id uuid NOT NULL, term_id uuid NOT NULL, revision integer NOT NULL CHECK(revision>0),
 first_day date NOT NULL, at_minute integer NOT NULL CHECK(at_minute BETWEEN 0 AND 1439),
 every_weeks integer NOT NULL CHECK(every_weeks IN (2,4)),
 effective date NOT NULL CHECK(extract(isodow FROM effective)=1),
 created_by uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(org_id,term_id,revision),
 FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
 FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id)
);
CREATE VIEW council_weeks WITH (security_invoker=true) AS
 SELECT t.org_id,t.id term_id,w.monday,w.monday+6 sunday,s.revision,
 CASE WHEN w.monday+6>=s.first_day AND
    ((w.monday+6-s.first_day)/7)%s.every_weeks=0 THEN
    w.monday+extract(isodow FROM s.first_day)::int-1 END regular_on,
 s.at_minute,s.every_weeks
 FROM terms t CROSS JOIN LATERAL generate_series(0,(t.ends_on-t.starts_on+extract(isodow FROM t.starts_on)::int-1)/7) idx
 CROSS JOIN LATERAL (SELECT t.starts_on-extract(isodow FROM t.starts_on)::int+1+idx*7 AS monday) w
 JOIN LATERAL (SELECT * FROM council_schedules cs WHERE cs.org_id=t.org_id AND cs.term_id=t.id
     AND cs.effective<=w.monday ORDER BY revision DESC LIMIT 1) s ON true
 WHERE w.monday+6<=t.ends_on OR
 (w.monday+6>=s.first_day AND ((w.monday+6-s.first_day)/7)%s.every_weeks=0
  AND w.monday+extract(isodow FROM s.first_day)::int-1<=t.ends_on);
CREATE TABLE weekly_notes (
 org_id uuid NOT NULL,term_id uuid NOT NULL, monday date NOT NULL CHECK(extract(isodow FROM monday)=1),
 user_id uuid NOT NULL,revision integer NOT NULL CHECK(revision>0),
 finished text NOT NULL,planned text NOT NULL,blocked text NOT NULL,
 posted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(org_id,term_id,monday,user_id,revision),
 FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
 FOREIGN KEY(org_id,user_id) REFERENCES users(org_id,id)
);
ALTER TABLE meetings ADD COLUMN regular_on date, ADD COLUMN briefing text[] NOT NULL DEFAULT '{}';
CREATE UNIQUE INDEX one_regular_meeting ON meetings(org_id,term_id,regular_on)
 WHERE regular_on IS NOT NULL AND phase<>'cancelled';
ALTER TABLE meeting_members ADD COLUMN seat_role text;
CREATE TABLE opinion_windows (
 meeting_id uuid NOT NULL REFERENCES meetings(id), position integer NOT NULL CHECK(position>0),
 opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(meeting_id,position)
);
CREATE TABLE agenda_opinions (
 meeting_id uuid NOT NULL,position integer NOT NULL,user_id uuid NOT NULL,
 body text NOT NULL CHECK(length(btrim(body)) BETWEEN 1 AND 500),
 posted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
 PRIMARY KEY(meeting_id,position,user_id),
 FOREIGN KEY(meeting_id,position) REFERENCES opinion_windows(meeting_id,position),
 FOREIGN KEY(meeting_id,user_id) REFERENCES meeting_members(meeting_id,user_id)
);
ALTER TABLE votes ADD COLUMN rule text NOT NULL DEFAULT 'general'
 CHECK(rule IN ('general','bylaw','charter','emergency','duty')),
 ADD COLUMN subject_id uuid REFERENCES users(id),
 ADD CHECK((rule='duty')=(subject_id IS NOT NULL)),
 ADD CHECK(rule<>'charter' OR NOT secret),
 ADD CHECK(rule='general' OR (options[1]='찬성' AND options[2]='반대' AND (cardinality(options)=2
    OR (cardinality(options)=3 AND options[3]='기권'))));

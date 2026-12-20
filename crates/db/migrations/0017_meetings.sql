-- One convened meeting at a time. Previously posted minutes may be awaiting
-- confirmation without blocking the next meeting.
CREATE TABLE meetings (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    room_id uuid NOT NULL,
    host uuid NOT NULL,
    title text NOT NULL CHECK(length(title) BETWEEN 1 AND 120),
    agenda text[] NOT NULL CHECK(cardinality(agenda) BETWEEN 1 AND 20),
    position int NOT NULL DEFAULT 1 CHECK(position BETWEEN 1 AND cardinality(agenda)),
    phase text NOT NULL DEFAULT 'lobby' CHECK(phase IN ('lobby','live','draft','review','done','cancelled')),
    revision integer NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    started_at timestamptz,
    ended_at timestamptz,
    posted_at timestamptz,
    record_id uuid UNIQUE REFERENCES record_versions(id),
    UNIQUE(room_id,id),
    FOREIGN KEY(org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
    FOREIGN KEY(org_id,host) REFERENCES users(org_id,id),
    CHECK((phase='done')=(record_id IS NOT NULL))
);
CREATE UNIQUE INDEX live_room_meeting ON meetings(room_id) WHERE phase IN ('lobby','live');
CREATE INDEX meeting_timeline ON meetings(room_id,created_at DESC);
CREATE INDEX awaiting_minutes ON meetings(posted_at) WHERE phase='review';

CREATE TABLE meeting_members (
    meeting_id uuid NOT NULL REFERENCES meetings(id),
    user_id uuid NOT NULL REFERENCES users(id),
    name text NOT NULL,
    attended boolean NOT NULL DEFAULT false,
    consent boolean NOT NULL DEFAULT false,
    seen_at timestamptz,
    session_id uuid REFERENCES sessions(id) ON DELETE SET NULL,
    confirmed_at timestamptz,
    deemed boolean NOT NULL DEFAULT false,
    PRIMARY KEY(meeting_id,user_id)
);
CREATE TABLE votes (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    meeting_id uuid NOT NULL REFERENCES meetings(id),
    position int NOT NULL,
    title text NOT NULL CHECK(length(title) BETWEEN 1 AND 120),
    options text[] NOT NULL CHECK(cardinality(options) BETWEEN 2 AND 8),
    secret boolean NOT NULL,
    excluded uuid[] NOT NULL,
    counts integer[] NOT NULL CHECK(cardinality(counts)=cardinality(options)),
    opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    closes_at timestamptz NOT NULL,
    decision integer CHECK(decision IN (0,1)),
    decided_by uuid REFERENCES users(id),
    UNIQUE(meeting_id,id,secret)
);
CREATE INDEX meeting_votes ON votes(meeting_id,opened_at);
-- No choice, timestamp, serial number or request fingerprint for a secret
-- voter. Only the cumulative counters in votes retain anonymous choices.
CREATE TABLE vote_participation (
    meeting_id uuid NOT NULL,
    vote_id uuid NOT NULL,
    user_id uuid NOT NULL,
    secret boolean NOT NULL,
    selection integer,
    PRIMARY KEY(vote_id,user_id),
    FOREIGN KEY(meeting_id,vote_id,secret) REFERENCES votes(meeting_id,id,secret),
    FOREIGN KEY(meeting_id,user_id) REFERENCES meeting_members(meeting_id,user_id),
    CHECK(secret=(selection IS NULL))
);
CREATE TABLE minutes_versions (
    meeting_id uuid NOT NULL REFERENCES meetings(id),
    revision int NOT NULL,
    notes jsonb NOT NULL,
    tasks jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(meeting_id,revision)
);
CREATE TABLE meeting_tasks (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    meeting_id uuid NOT NULL REFERENCES meetings(id),
    record_id uuid NOT NULL REFERENCES record_versions(id),
    ordinal int NOT NULL,
    title text NOT NULL,
    owner_id uuid NOT NULL,
    due_on date NOT NULL,
    UNIQUE(meeting_id,ordinal),
    FOREIGN KEY(meeting_id,owner_id) REFERENCES meeting_members(meeting_id,user_id)
);
ALTER TABLE messages ADD COLUMN meeting_id uuid,
    ADD COLUMN agenda_number int,
    ADD COLUMN meeting_event text CHECK(meeting_event IN ('agenda','vote','end')),
    ADD COLUMN vote_id uuid REFERENCES votes(id),
    ADD FOREIGN KEY(room_id,meeting_id) REFERENCES meetings(room_id,id),
    ADD CHECK((meeting_id IS NULL)=(agenda_number IS NULL));
CREATE INDEX meeting_chat ON messages(meeting_id,agenda_number,seq) WHERE meeting_id IS NOT NULL;

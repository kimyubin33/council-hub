-- KST is used for day boundaries. Instants are UTC epoch seconds and end is exclusive.
CREATE TABLE events (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    created_by uuid NOT NULL,
    room_id uuid,
    revision integer NOT NULL DEFAULT 1 CHECK (revision>0),
    details jsonb NOT NULL CHECK (jsonb_typeof(details)='object'),
    deleted boolean NOT NULL DEFAULT false,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id),
    FOREIGN KEY(org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id)
);
CREATE INDEX event_scopes ON events(term_id,room_id,created_by) WHERE NOT deleted;
CREATE TABLE event_reads (
    event_id uuid NOT NULL REFERENCES events(id),
    revision integer NOT NULL,
    occurrence bigint NOT NULL,
    user_id uuid NOT NULL REFERENCES users(id),
    PRIMARY KEY(event_id,revision,occurrence,user_id)
);
-- One revocable feed per member and term. The bearer value is never persisted.
CREATE TABLE calendar_feeds (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    user_id uuid NOT NULL,
    session_id uuid NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    fingerprint bytea UNIQUE NOT NULL,
    PRIMARY KEY(term_id,user_id),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY(org_id,user_id) REFERENCES users(org_id,id)
);

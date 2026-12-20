-- Durable, per-recipient delivery. Only references to published rounds are stored.
CREATE TABLE notifications (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    recipient uuid NOT NULL,
    version_id uuid NOT NULL,
    round integer NOT NULL,
    kind text NOT NULL CHECK (kind IN ('requested','reminder','approved','rejected')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    read_at timestamptz,
    resolved_at timestamptz,
    changed_id uuid NOT NULL DEFAULT uuidv7(),
    UNIQUE (version_id,round,recipient,kind),
    FOREIGN KEY (org_id,term_id,version_id,round)
        REFERENCES approval_rounds(org_id,term_id,version_id,round),
    FOREIGN KEY (org_id,recipient) REFERENCES users(org_id,id),
    CHECK (resolved_at IS NULL OR kind IN ('requested','reminder'))
);
CREATE INDEX notifications_inbox ON notifications(org_id,term_id,recipient,id DESC);
CREATE INDEX notifications_changes ON notifications(org_id,term_id,recipient,changed_id DESC);
CREATE INDEX notifications_pending ON notifications(org_id,term_id,version_id,round)
    WHERE resolved_at IS NULL AND kind IN ('requested','reminder');

-- Only the server handles FCM registration tokens. Each active login has at
-- most one destination. Rebinding a token invalidates its previous address.
CREATE TABLE push_devices (
    session_id uuid PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
    term_id uuid NOT NULL REFERENCES terms(id),
    token text NOT NULL UNIQUE CHECK (length(token) BETWEEN 20 AND 4096),
    binding uuid NOT NULL UNIQUE DEFAULT uuidv7(),
    delivered text[] NOT NULL DEFAULT '{}',
    next_attempt timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX push_devices_due ON push_devices(next_attempt);

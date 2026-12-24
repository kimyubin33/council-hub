-- A passwordless account must have a verified Google identity by commit.
ALTER TABLE users DROP CONSTRAINT users_have_credentials,
    ADD COLUMN google_ref uuid GENERATED ALWAYS AS (CASE WHEN password_hash IS NULL THEN id END) STORED,
    ADD FOREIGN KEY(org_id,google_ref) REFERENCES google_identities(org_id,user_id)
        DEFERRABLE INITIALLY DEFERRED;

-- A newly approved treasurer holds a seat, but cannot be assigned work until
-- the authenticator is confirmed. Keep the existing archival rules intact.
CREATE OR REPLACE VIEW current_memberships WITH (security_invoker = true) AS
    SELECT m.* FROM memberships m
    JOIN terms t ON (t.org_id,t.id) = (m.org_id,m.term_id)
    JOIN users u ON (u.org_id,u.id) = (m.org_id,m.user_id)
    WHERE m.revoked_at IS NULL AND u.disabled_at IS NULL AND t.closed_at IS NULL
      AND (m.role<>'TREASURER' OR u.password_hash IS NOT NULL OR u.totp_secret IS NOT NULL)
      AND (CURRENT_TIMESTAMP AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on;

CREATE OR REPLACE VIEW accessible_memberships WITH (security_invoker = true) AS
    SELECT m.*, (t.closed_at IS NOT NULL OR d.today > t.ends_on) AS archived,
           LEAST(now(), t.closed_at,
               ((t.ends_on + 1)::timestamp AT TIME ZONE 'Asia/Seoul') - interval '1 microsecond') AS access_at
    FROM memberships m
    JOIN terms t ON (t.org_id,t.id)=(m.org_id,m.term_id)
    JOIN users u ON (u.org_id,u.id)=(m.org_id,m.user_id)
    CROSS JOIN (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date AS today) d
    WHERE m.revoked_at IS NULL AND u.disabled_at IS NULL AND t.starts_on<=d.today
      AND (m.role<>'TREASURER' OR u.password_hash IS NOT NULL OR u.totp_secret IS NOT NULL)
      AND (m.role<>'ADMIN' OR (t.closed_at IS NULL AND d.today<=t.ends_on));

CREATE TABLE join_tickets (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    subject text NOT NULL,
    email text NOT NULL,
    token_hash bytea NOT NULL UNIQUE CHECK(octet_length(token_hash)=32),
    device_name text NOT NULL,
    expires_at timestamptz NOT NULL,
    pending_secret bytea CHECK(octet_length(pending_secret)=48),
    PRIMARY KEY(org_id,term_id,subject),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id)
);
CREATE INDEX join_ticket_expiry ON join_tickets(expires_at);

CREATE TABLE join_requests (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    subject text NOT NULL,
    email text NOT NULL,
    name text NOT NULL CHECK(length(name) BETWEEN 1 AND 80),
    department_id uuid NOT NULL,
    department_name text NOT NULL,
    role text NOT NULL CHECK(role IN ('TREASURER','DEPT_LEAD')),
    consent_version text NOT NULL,
    submitted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL,
    state text NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','cancelled','approved','rejected','expired')),
    version int NOT NULL DEFAULT 1,
    reviewed_by uuid,
    reviewer_role text CHECK(reviewer_role IN ('PRESIDENT','VICE_PRESIDENT')),
    resolved_at timestamptz,
    reason text,
    user_id uuid,
    CHECK((state='approved')=(user_id IS NOT NULL)),
    CHECK((state='rejected')=(reason IS NOT NULL)),
    CHECK((state IN ('approved','rejected'))=(reviewed_by IS NOT NULL)),
    CHECK((reviewed_by IS NULL)=(reviewer_role IS NULL)),
    CHECK(reviewed_by<>user_id),
    CHECK((state='pending')=(resolved_at IS NULL)),
    FOREIGN KEY(org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id),
    FOREIGN KEY(org_id,reviewed_by) REFERENCES users(org_id,id),
    FOREIGN KEY(org_id,user_id) REFERENCES users(org_id,id)
);
CREATE UNIQUE INDEX join_pending ON join_requests(org_id,term_id,subject) WHERE state='pending';
CREATE INDEX join_history ON join_requests(org_id,term_id,subject,submitted_at DESC);
CREATE INDEX join_inbox ON join_requests(org_id,term_id,submitted_at DESC);
CREATE UNIQUE INDEX join_approved ON join_requests(org_id,term_id,subject) WHERE state='approved';

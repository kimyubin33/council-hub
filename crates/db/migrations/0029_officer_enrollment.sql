-- A Google-only user has no local password and must have an authenticator.
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL,
    ADD CONSTRAINT users_have_credentials CHECK (password_hash IS NOT NULL OR totp_secret IS NOT NULL);

-- Reserve an account ID without creating a login, membership, or session.
CREATE TABLE officer_enrollments (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('PRESIDENT','VICE_PRESIDENT')),
    email text NOT NULL CHECK (email = lower(btrim(email)) AND email <> ''),
    name text NOT NULL CHECK (btrim(name) <> ''),
    account_id uuid NOT NULL,
    existing_account boolean NOT NULL,
    expected_subject text,
    issued_by text NOT NULL DEFAULT session_user,
    issued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    code_hash bytea UNIQUE CHECK (octet_length(code_hash)=32),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    -- Each new Google sign-in supersedes the previous enrollment token.
    enrollment_hash bytea UNIQUE CHECK (octet_length(enrollment_hash)=32),
    token_until timestamptz,
    token_subject text,
    device_name text,
    consumed_at timestamptz,
    bound_subject text,
    pending_until timestamptz,
    pending_secret bytea CHECK (octet_length(pending_secret)=48),
    activated_at timestamptz,
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    CHECK ((consumed_at IS NULL) = (bound_subject IS NULL)),
    CHECK (consumed_at IS NULL OR code_hash IS NULL),
    CHECK (activated_at IS NULL OR (revoked_at IS NULL AND consumed_at IS NOT NULL)),
    CHECK ((activated_at IS NULL AND revoked_at IS NULL)
        OR (code_hash IS NULL AND enrollment_hash IS NULL AND pending_secret IS NULL))
);
CREATE UNIQUE INDEX one_officer_slot ON officer_enrollments(org_id,term_id,role) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX one_officer_address ON officer_enrollments(org_id,term_id,email) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX one_officer_person ON officer_enrollments(org_id,term_id,account_id) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX one_officer_subject ON officer_enrollments(org_id,term_id,bound_subject) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX one_officer_expected ON officer_enrollments(org_id,term_id,expected_subject) WHERE revoked_at IS NULL;

CREATE VIEW current_google_officers WITH (security_invoker = true) AS
    SELECT m.org_id,m.term_id,m.user_id,m.role
    FROM current_memberships m
    JOIN officer_enrollments e ON (m.org_id,m.term_id,m.user_id,m.role)=(e.org_id,e.term_id,e.account_id,e.role)
    JOIN google_identities g ON (g.org_id,g.user_id,g.subject)=(e.org_id,e.account_id,e.bound_subject)
    WHERE e.activated_at IS NOT NULL AND e.revoked_at IS NULL;

-- Failed attempts survive token rotation and process restarts.
CREATE TABLE officer_attempts (
    bucket bytea PRIMARY KEY CHECK (octet_length(bucket)=32),
    failures smallint NOT NULL CHECK (failures BETWEEN 1 AND 5),
    until_at timestamptz NOT NULL
);

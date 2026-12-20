ALTER TABLE users
    ADD COLUMN privacy_consented_at timestamptz,
    ADD COLUMN failed_attempts smallint NOT NULL DEFAULT 0 CHECK (failed_attempts BETWEEN 0 AND 4),
    ADD COLUMN locked_until timestamptz,
    ADD COLUMN totp_secret bytea CHECK (octet_length(totp_secret) = 48),
    ADD COLUMN last_totp_step bigint,
    ADD CHECK ((totp_secret IS NULL) = (last_totp_step IS NULL));

ALTER TABLE sessions ADD COLUMN totp_verified boolean NOT NULL DEFAULT false;

-- Only current mandates confer authority. A session does not snapshot a role.
CREATE VIEW current_memberships WITH (security_invoker = true) AS
    SELECT m.* FROM memberships m
    JOIN terms t ON (t.org_id,t.id) = (m.org_id,m.term_id)
    JOIN users u ON (u.org_id,u.id) = (m.org_id,m.user_id)
    WHERE m.revoked_at IS NULL AND u.disabled_at IS NULL AND t.closed_at IS NULL
      AND (CURRENT_TIMESTAMP AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on;

CREATE TABLE invites (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    email text NOT NULL CHECK (email <> '' AND email = lower(btrim(email))),
    role text NOT NULL CHECK (role IN (
        'PRESIDENT','VICE_PRESIDENT','TREASURER','DEPT_LEAD','AUDITOR','ADMIN'
    )),
    department_id uuid,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    -- Reserve the account id before enrollment to bind the encrypted TOTP secret.
    account_id uuid NOT NULL UNIQUE DEFAULT uuidv7() CHECK (uuid_extract_version(account_id) IS NOT DISTINCT FROM 7),
    totp_secret bytea CHECK (octet_length(totp_secret) = 48),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    president_id uuid,
    vice_president_id uuid,
    bootstrap boolean NOT NULL DEFAULT false,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '48 hours',
    accepted_at timestamptz,
    revoked_at timestamptz,
    CHECK (bootstrap = (created_by IS NULL)),
    CHECK (NOT bootstrap OR role IN ('ADMIN','PRESIDENT','VICE_PRESIDENT')),
    CHECK (president_id <> vice_president_id),
    CHECK (created_by <> president_id AND created_by <> vice_president_id),
    CHECK ((role IN ('TREASURER','DEPT_LEAD')) = (department_id IS NOT NULL)),
    CHECK (accepted_at IS NULL OR (revoked_at IS NULL AND totp_secret IS NULL AND
           (bootstrap OR (president_id IS NOT NULL AND vice_president_id IS NOT NULL)))),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY (org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,president_id) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,vice_president_id) REFERENCES users(org_id,id)
);
CREATE UNIQUE INDEX pending_invite ON invites(org_id,email)
    WHERE accepted_at IS NULL AND revoked_at IS NULL;

-- A password check grants a short-lived, single-use challenge, never a session.
CREATE TABLE login_challenges (
    org_id uuid NOT NULL,
    user_id uuid NOT NULL,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    device_name text NOT NULL CHECK (btrim(device_name) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '5 minutes',
    PRIMARY KEY (org_id,user_id),
    CHECK (created_by = user_id),
    FOREIGN KEY (org_id,user_id) REFERENCES users(org_id,id)
);
CREATE INDEX sessions_by_account ON sessions(org_id,user_id,created_at DESC);

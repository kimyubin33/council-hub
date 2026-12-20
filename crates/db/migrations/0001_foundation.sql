-- The primary key of orgs is itself the tenant identifier.
-- A null created_by is reserved for bootstrap and system actions.
CREATE TABLE orgs (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    name text NOT NULL CHECK (btrim(name) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid
);

CREATE TABLE users (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    email text NOT NULL CHECK (email = btrim(email) AND email <> ''),
    name text NOT NULL CHECK (btrim(name) <> ''),
    password_hash text NOT NULL CHECK (password_hash LIKE '$argon2id$%'),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    UNIQUE (org_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);
CREATE UNIQUE INDEX users_email ON users(org_id, lower(email));

ALTER TABLE orgs ADD FOREIGN KEY (id, created_by)
    REFERENCES users(org_id, id) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE terms (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    name text NOT NULL CHECK (btrim(name) <> ''),
    starts_on date NOT NULL,
    ends_on date NOT NULL,
    closed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    CHECK (starts_on <= ends_on),
    UNIQUE (org_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);

CREATE TABLE departments (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    name text NOT NULL CHECK (btrim(name) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    UNIQUE (org_id, term_id, id),
    UNIQUE (org_id, term_id, name),
    FOREIGN KEY (org_id, term_id) REFERENCES terms(org_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);

CREATE TABLE memberships (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    user_id uuid NOT NULL,
    department_id uuid,
    role text NOT NULL CHECK (role IN (
        'PRESIDENT', 'VICE_PRESIDENT', 'TREASURER', 'DEPT_LEAD', 'AUDITOR', 'ADMIN'
    )),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    revoked_at timestamptz,
    CHECK (revoked_at IS NULL OR revoked_at >= created_at),
    CHECK ((role IN ('TREASURER', 'DEPT_LEAD')) = (department_id IS NOT NULL)),
    FOREIGN KEY (org_id, term_id) REFERENCES terms(org_id, id),
    FOREIGN KEY (org_id, user_id) REFERENCES users(org_id, id),
    FOREIGN KEY (org_id, term_id, department_id) REFERENCES departments(org_id, term_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);
-- Revoked memberships remain available for term history.
CREATE UNIQUE INDEX one_active_membership ON memberships(org_id, term_id, user_id)
    WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX one_active_officer ON memberships(org_id, term_id, role)
    WHERE revoked_at IS NULL AND role IN ('PRESIDENT', 'VICE_PRESIDENT');

CREATE TABLE sessions (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    user_id uuid NOT NULL,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    device_name text NOT NULL CHECK (btrim(device_name) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    last_used_at timestamptz NOT NULL DEFAULT now(),
    revoked_at timestamptz,
    CHECK (last_used_at >= created_at),
    CHECK (revoked_at IS NULL OR revoked_at >= created_at),
    FOREIGN KEY (org_id, user_id) REFERENCES users(org_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);
CREATE INDEX active_user_sessions ON sessions(org_id, user_id, last_used_at DESC)
    WHERE revoked_at IS NULL;

CREATE TABLE audit_log (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    term_id uuid,
    created_by uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    action text NOT NULL CHECK (btrim(action) <> ''),
    target_type text NOT NULL CHECK (btrim(target_type) <> ''),
    target_id uuid NOT NULL CHECK (uuid_extract_version(target_id) IS NOT DISTINCT FROM 7),
    before_state jsonb,
    after_state jsonb,
    seq bigint NOT NULL CHECK (seq > 0),
    prev_hash bytea NOT NULL CHECK (octet_length(prev_hash) = 32),
    hash bytea NOT NULL CHECK (octet_length(hash) = 32),
    UNIQUE (org_id, seq),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id),
    FOREIGN KEY (org_id, term_id) REFERENCES terms(org_id, id)
);
CREATE INDEX audit_timeline ON audit_log(org_id, created_at DESC, id DESC);

-- Versioned field order. Epoch microseconds avoid dependence on the session
-- timezone. The flags distinguish a SQL NULL from an explicit JSON null.
CREATE FUNCTION audit_digest_v1(event audit_log) RETURNS bytea
LANGUAGE sql STABLE AS $$
    SELECT sha256(event.prev_hash || convert_to(jsonb_build_array(
        'council-audit-v1', event.org_id, event.seq, event.id, event.term_id,
        event.created_by, (extract(epoch FROM event.created_at) * 1000000)::bigint,
        event.action, event.target_type, event.target_id,
        event.before_state IS NULL, event.before_state,
        event.after_state IS NULL, event.after_state
    )::text, 'UTF8'));
$$;

CREATE FUNCTION chain_audit_event() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    -- Lock an existing row even when two first events arrive together.
    PERFORM 1 FROM orgs WHERE id = NEW.org_id FOR NO KEY UPDATE;
    SELECT seq + 1, hash INTO NEW.seq, NEW.prev_hash
        FROM audit_log WHERE org_id = NEW.org_id ORDER BY seq DESC LIMIT 1;
    IF NOT FOUND THEN
        NEW.seq := 1;
        NEW.prev_hash := decode(repeat('00', 32), 'hex');
    END IF;
    NEW.hash := audit_digest_v1(NEW);
    RETURN NEW;
END;
$$;

CREATE TRIGGER audit_chain BEFORE INSERT ON audit_log
    FOR EACH ROW EXECUTE FUNCTION chain_audit_event();

CREATE VIEW audit_chain_errors WITH (security_invoker = true) AS
    SELECT org_id, seq FROM (
        SELECT org_id, seq, prev_hash, hash, audit_digest_v1(a) AS expected_hash,
               row_number() OVER chain AS expected_seq,
               lag(hash, 1, decode(repeat('00', 32), 'hex')) OVER chain AS expected_prev
        FROM audit_log a WINDOW chain AS (PARTITION BY org_id ORDER BY seq)
    ) checked
    WHERE seq <> expected_seq OR hash <> expected_hash OR prev_hash <> expected_prev;

CREATE FUNCTION reject_audit_mutation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'audit_log is append-only' USING ERRCODE = '42501';
END;
$$;

REVOKE UPDATE, DELETE, TRUNCATE ON audit_log FROM PUBLIC;
CREATE TRIGGER audit_append_only
    BEFORE UPDATE OR DELETE OR TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION reject_audit_mutation();

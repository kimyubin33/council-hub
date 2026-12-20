-- Drafts and the append-only submission history have separate lifetimes.
CREATE TABLE documents (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    kind text NOT NULL CHECK (kind IN ('plan','letter','other')),
    matter text NOT NULL DEFAULT 'Ordinary' CHECK (matter IN
        ('Ordinary','RoleChange','ApprovalRuleChange','RegulationAmendment')),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision>0),
    draft jsonb CHECK (jsonb_typeof(draft)='object'),
    UNIQUE(org_id,term_id,id),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);

CREATE TABLE document_conflicts (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    document_id uuid NOT NULL,
    user_id uuid NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(document_id,user_id),
    FOREIGN KEY (org_id,term_id,document_id) REFERENCES documents(org_id,term_id,id),
    FOREIGN KEY (org_id,user_id) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);

CREATE TABLE document_versions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    document_id uuid NOT NULL,
    number integer NOT NULL CHECK (number>0),
    author_role text NOT NULL CHECK (author_role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER','DEPT_LEAD')),
    department_id uuid NOT NULL,
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 200),
    body text NOT NULL CHECK (length(btrim(body)) BETWEEN 1 AND 20000),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_by uuid NOT NULL,
    UNIQUE (document_id,number),
    UNIQUE (org_id,term_id,id),
    FOREIGN KEY (org_id,term_id,document_id) REFERENCES documents(org_id,term_id,id),
    FOREIGN KEY (org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);

CREATE TABLE approval_rounds (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    version_id uuid NOT NULL,
    round integer NOT NULL CHECK (round>0),
    department_id uuid NOT NULL,
    requested_at bigint NOT NULL CHECK (requested_at>=0),
    corrected_by uuid,
    CHECK ((round=1)=(corrected_by IS NULL)),
    PRIMARY KEY (version_id,round),
    UNIQUE (org_id,term_id,version_id,round),
    FOREIGN KEY (org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id),
    FOREIGN KEY (org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id),
    FOREIGN KEY (org_id,corrected_by) REFERENCES users(org_id,id)
);

-- Persist the previous electorate independently of the live roster, so changes
-- between requests can invalidate an unfinished vote even after a restart.
CREATE TABLE delegation_rosters (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    observed_at bigint NOT NULL,
    members jsonb NOT NULL CHECK (jsonb_typeof(members)='array'),
    PRIMARY KEY(org_id,term_id),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id)
);
CREATE TABLE delegations (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    entry jsonb NOT NULL,
    id uuid GENERATED ALWAYS AS ((entry->>'id')::uuid) STORED PRIMARY KEY,
    absent uuid GENERATED ALWAYS AS ((entry->>'absent')::uuid) STORED NOT NULL,
    delegate uuid GENERATED ALWAYS AS ((entry->>'delegate')::uuid) STORED NOT NULL,
    created_by uuid GENERATED ALWAYS AS ((entry->>'proposed_by')::uuid) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7 AND absent<>delegate),
    CHECK ((entry->>'starts_at')::bigint < (entry->>'ends_at')::bigint),
    UNIQUE (org_id,term_id,id),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY (org_id,absent) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,delegate) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE UNIQUE INDEX one_acting_officer ON delegations(org_id,term_id)
    WHERE entry->>'status'='Active';

CREATE TABLE approval_steps (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    version_id uuid NOT NULL,
    round integer NOT NULL,
    position smallint NOT NULL CHECK (position IN (1,2)),
    kind text NOT NULL CHECK (kind IN ('President','VicePresident','DeptLead')),
    decision text NOT NULL DEFAULT 'Pending' CHECK (decision IN ('Pending','Approved','Rejected')),
    reviewer uuid,
    decided_at timestamptz,
    reason text,
    delegation_id uuid,
    PRIMARY KEY (version_id,round,position),
    UNIQUE (version_id,round,kind),
    UNIQUE (version_id,round,reviewer),
    CHECK ((decision='Pending')=(reviewer IS NULL) AND (reviewer IS NULL)=(decided_at IS NULL)),
    CHECK ((decision='Rejected')=(reason IS NOT NULL) AND length(btrim(reason)) BETWEEN 10 AND 4000),
    CHECK (delegation_id IS NULL OR (reviewer IS NOT NULL AND kind<>'DeptLead')),
    FOREIGN KEY (org_id,term_id,version_id,round) REFERENCES approval_rounds(org_id,term_id,version_id,round),
    FOREIGN KEY (org_id,reviewer) REFERENCES users(org_id,id),
    FOREIGN KEY (org_id,term_id,delegation_id) REFERENCES delegations(org_id,term_id,id)
);
CREATE TABLE comments (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    version_id uuid NOT NULL,
    round integer NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_by uuid NOT NULL,
    body text NOT NULL CHECK (length(btrim(body)) BETWEEN 1 AND 4000),
    FOREIGN KEY (org_id,term_id,version_id,round) REFERENCES approval_rounds(org_id,term_id,version_id,round),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX comments_by_version ON comments(version_id,round,created_at,id);

CREATE TABLE approval_requests (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    request_key text NOT NULL CHECK (length(request_key) BETWEEN 1 AND 128),
    digest bytea NOT NULL CHECK (octet_length(digest)=32),
    receipt jsonb NOT NULL,
    PRIMARY KEY (org_id,term_id,created_by,request_key),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);

CREATE FUNCTION protect_submission() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'immutable approval history' USING ERRCODE = '42501';
END;
$$;
CREATE TRIGGER immutable_version BEFORE UPDATE OR DELETE OR TRUNCATE ON document_versions
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER immutable_round BEFORE UPDATE OR DELETE OR TRUNCATE ON approval_rounds
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER immutable_comment BEFORE UPDATE OR DELETE OR TRUNCATE ON comments
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER retain_steps BEFORE DELETE OR TRUNCATE ON approval_steps
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER immutable_decisions BEFORE UPDATE ON approval_steps FOR EACH ROW
    WHEN (OLD.decision<>'Pending' OR NEW.decision='Pending' OR
        (OLD.org_id,OLD.term_id,OLD.version_id,OLD.round,OLD.position,OLD.kind) IS DISTINCT FROM
        (NEW.org_id,NEW.term_id,NEW.version_id,NEW.round,NEW.position,NEW.kind))
    EXECUTE FUNCTION protect_submission();

-- No second copy of the text. Each published version keeps its own stable link.
-- A department correction replaces the effective assignment, never the original.
CREATE OR REPLACE VIEW official_records WITH (security_invoker = true, security_barrier = true) AS
    SELECT v.id,v.org_id,v.term_id,v.room_id,r.department_id,d.name AS department,
           v.kind,v.status,v.version,v.title,v.body,v.published_at
    FROM record_versions v
    JOIN rooms r ON (r.org_id,r.term_id,r.id)=(v.org_id,v.term_id,v.room_id)
    LEFT JOIN departments d ON (d.org_id,d.term_id,d.id)=(r.org_id,r.term_id,r.department_id)
    WHERE published_at<=now() AND (
        (v.kind='document' AND v.status IN ('InReview','Approved','Rejected')) OR
        (v.kind='ledger' AND v.status='Posted') OR
        (v.kind='minutes' AND v.status='Confirmed') OR
        (v.kind='report' AND v.status IN ('Scheduled','Reported'))
    )
    UNION ALL
    SELECT v.id,v.org_id,v.term_id,r.id,d.id,d.name,'document',
        CASE WHEN 'Rejected' IN (a.decision,b.decision) THEN 'Rejected'
             WHEN a.decision='Approved' AND b.decision='Approved' THEN 'Approved'
             ELSE 'InReview' END, v.number,v.title,v.body,v.created_at
    FROM document_versions v
    JOIN LATERAL (SELECT round,department_id FROM approval_rounds
        WHERE version_id=v.id ORDER BY round DESC LIMIT 1) latest ON true
    JOIN departments d ON (d.org_id,d.term_id,d.id)=(v.org_id,v.term_id,latest.department_id)
    JOIN rooms r ON (r.org_id,r.term_id,r.department_id)=(v.org_id,v.term_id,d.id)
    JOIN approval_steps a ON (a.version_id,a.round,a.position)=(v.id,latest.round,1)
    JOIN approval_steps b ON (b.version_id,b.round,b.position)=(v.id,latest.round,2);

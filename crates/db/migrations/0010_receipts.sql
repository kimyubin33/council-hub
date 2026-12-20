-- Originals, handovers, physical checks and settlement attempts are separate,
-- append-only facts. An adverse decision never overwrites the previous evidence.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    ADD CHECK (kind IN ('plan','letter','other','settings','budget','expense','loss','supplement')),
    ADD CHECK (kind NOT IN ('loss','supplement') OR matter='Ordinary');
ALTER TABLE expense_requests ADD UNIQUE(org_id,term_id,id);

CREATE TABLE binders (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    semester smallint NOT NULL CHECK (semester IN (1,2)),
    volume integer NOT NULL CHECK (volume>0),
    location text NOT NULL CHECK(length(btrim(location)) BETWEEN 1 AND 160),
    UNIQUE(term_id,semester,volume),
    UNIQUE(org_id,term_id,id),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id)
);

CREATE TABLE receipts (
    id uuid PRIMARY KEY CHECK(uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    expense_id uuid NOT NULL,
    spender uuid NOT NULL,
    captured_on date NOT NULL,
    serial integer NOT NULL CHECK(serial>0),
    number text NOT NULL,
    electronic boolean NOT NULL,
    file_id uuid NOT NULL UNIQUE,
    filename text NOT NULL,
    original bytea NOT NULL CHECK(octet_length(original) BETWEEN 1 AND 104857600),
    digest bytea NOT NULL CHECK(sha256(original)=digest),
    spent_on date NOT NULL CHECK(spent_on<=captured_on),
    vendor text NOT NULL CHECK(length(btrim(vendor)) BETWEEN 1 AND 160),
    amount bigint NOT NULL CHECK(amount>0),
    late boolean NOT NULL,
    duplicate boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(org_id,number),
    UNIQUE(org_id,term_id,id),
    UNIQUE(id,spender,number),
    FOREIGN KEY(org_id,term_id,expense_id) REFERENCES expense_requests(org_id,term_id,id),
    FOREIGN KEY(org_id,expense_id) REFERENCES budget_reservations(org_id,expense_id),
    FOREIGN KEY(org_id,spender) REFERENCES users(org_id,id)
);
CREATE UNIQUE INDEX receipt_serial ON receipts(org_id,extract(year FROM captured_on),serial);
CREATE INDEX receipt_expense ON receipts(expense_id,id);
CREATE INDEX receipt_hash ON receipts(org_id,digest);
CREATE INDEX receipt_details ON receipts(org_id,spent_on,vendor,amount);

CREATE TABLE receipt_exclusions (
    receipt_id uuid PRIMARY KEY REFERENCES receipts(id),
    reason text NOT NULL CHECK(length(btrim(reason)) BETWEEN 1 AND 500),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE receipt_deliveries (
    receipt_id uuid PRIMARY KEY,
    spender uuid NOT NULL,
    number text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(receipt_id,spender,number) REFERENCES receipts(id,spender,number)
);
CREATE TABLE receipt_checks (
    receipt_id uuid PRIMARY KEY REFERENCES receipt_deliveries(receipt_id),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    reviewer uuid NOT NULL,
    reviewer_department uuid NOT NULL,
    binder_id uuid,
    reason text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK ((binder_id IS NULL)<>(reason IS NULL) AND length(btrim(reason)) BETWEEN 1 AND 500),
    FOREIGN KEY(org_id,term_id,receipt_id) REFERENCES receipts(org_id,term_id,id),
    FOREIGN KEY(org_id,term_id,binder_id) REFERENCES binders(org_id,term_id,id),
    FOREIGN KEY(org_id,reviewer) REFERENCES users(org_id,id)
);
CREATE INDEX receipt_review_order ON receipt_checks(term_id,created_at DESC);
CREATE FUNCTION check_physical_review() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    SELECT m.department_id INTO NEW.reviewer_department FROM current_memberships m JOIN receipts r ON r.id=NEW.receipt_id
        WHERE m.term_id=r.term_id AND m.role='TREASURER' AND m.user_id=NEW.reviewer
        AND r.spender<>m.user_id;
    IF NEW.reviewer_department IS NULL OR
        (SELECT count(*) FROM (SELECT reviewer FROM receipt_checks WHERE term_id=NEW.term_id
            ORDER BY created_at DESC,receipt_id DESC LIMIT 2) q WHERE q.reviewer=NEW.reviewer)=2 THEN
        RAISE EXCEPTION 'ineligible physical reviewer' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER physical_review BEFORE INSERT ON receipt_checks
    FOR EACH ROW EXECUTE FUNCTION check_physical_review();

CREATE TABLE receipt_losses (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    receipt_id uuid NOT NULL,
    version_id uuid PRIMARY KEY,
    FOREIGN KEY(org_id,term_id,receipt_id) REFERENCES receipts(org_id,term_id,id),
    FOREIGN KEY(org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id)
);
CREATE INDEX loss_history ON receipt_losses(receipt_id,version_id DESC);

CREATE TABLE settlements (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    expense_id uuid NOT NULL,
    actual bigint NOT NULL CHECK(actual>0),
    reason text NOT NULL CHECK(length(reason)<=500),
    receipt_ids uuid[] NOT NULL CHECK(cardinality(receipt_ids)>0),
    supplement uuid UNIQUE,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(org_id,term_id,expense_id) REFERENCES expense_requests(org_id,term_id,id),
    FOREIGN KEY(org_id,expense_id) REFERENCES budget_reservations(org_id,expense_id),
    FOREIGN KEY(org_id,term_id,supplement) REFERENCES document_versions(org_id,term_id,id)
);
CREATE INDEX settlement_history ON settlements(expense_id,id DESC);
CREATE TABLE inspection_items (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    receipt_id uuid NOT NULL REFERENCES receipt_checks(receipt_id),
    picked_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(org_id,term_id,receipt_id) REFERENCES receipts(org_id,term_id,id),
    FOREIGN KEY(org_id,picked_by) REFERENCES users(org_id,id)
);
CREATE TABLE inspection_results (
    id uuid PRIMARY KEY REFERENCES inspection_items(id),
    org_id uuid NOT NULL,
    checked_by uuid NOT NULL,
    matched boolean NOT NULL,
    note text NOT NULL CHECK(length(note)<=500 AND (matched OR length(btrim(note))>0)),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY(org_id,checked_by) REFERENCES users(org_id,id)
);
DO $$
DECLARE tab text;
BEGIN
    FOREACH tab IN ARRAY ARRAY['binders','receipts','receipt_deliveries','receipt_checks',
        'receipt_losses','receipt_exclusions','settlements','inspection_items','inspection_results'] LOOP
        EXECUTE format('CREATE TRIGGER protect_history BEFORE UPDATE OR DELETE OR TRUNCATE ON %I
            FOR EACH STATEMENT EXECUTE FUNCTION protect_submission()',tab);
    END LOOP;
END;
$$;

CREATE VIEW evidence_decisions WITH (security_invoker=true) AS
    SELECT v.id,v.document_id,coalesce(a.reason,b.reason) AS reason,
        CASE WHEN 'Rejected' IN (a.decision,b.decision) THEN 'Rejected'
             WHEN a.decision='Approved' AND b.decision='Approved' THEN 'Approved'
             ELSE 'Pending' END AS status
    FROM document_versions v
    JOIN approval_steps a ON a.version_id=v.id AND a.round=1 AND a.position=1 AND a.kind='President'
    JOIN approval_steps b ON b.version_id=v.id AND b.round=1 AND b.position=2 AND b.kind='VicePresident';

CREATE VIEW receipt_state WITH (security_invoker=true) AS
    SELECT r.id,r.org_id,r.term_id,r.expense_id,r.spender,r.number,r.captured_on,r.serial,r.electronic,
           r.filename,encode(r.digest,'hex') AS hash,r.spent_on,r.vendor,r.amount,r.duplicate,r.late,
           c.reviewer,c.binder_id,b.location,b.semester,b.volume,coalesce(c.reason,z.reason) AS reason,
           d.receipt_id IS NOT NULL AS delivered,l.document_id AS loss_id,l.status AS loss_status,l.reason AS loss_reason,
           CASE WHEN z.receipt_id IS NOT NULL THEN 'Excluded'
                WHEN c.reason IS NOT NULL THEN 'Mismatch' WHEN c.binder_id IS NOT NULL THEN 'Confirmed'
                WHEN l.status='Approved' THEN 'Lost' WHEN l.status='Pending' THEN 'LossPending'
                WHEN d.receipt_id IS NOT NULL THEN 'Submitted' ELSE 'Pending' END AS status
    FROM receipts r LEFT JOIN receipt_deliveries d ON d.receipt_id=r.id
    LEFT JOIN receipt_exclusions z ON z.receipt_id=r.id
    LEFT JOIN receipt_checks c ON c.receipt_id=r.id LEFT JOIN binders b ON b.id=c.binder_id
    LEFT JOIN LATERAL (SELECT e.* FROM receipt_losses x JOIN evidence_decisions e ON e.id=x.version_id
        WHERE x.receipt_id=r.id ORDER BY x.version_id DESC LIMIT 1) l ON true;

CREATE VIEW settlement_state WITH (security_invoker=true) AS
    SELECT s.*,d.document_id,d.reason AS rejection,e.id AS entry_id,
        CASE WHEN e.id IS NOT NULL THEN 'Posted'
             WHEN d.status='Rejected' OR EXISTS(SELECT FROM receipt_checks c
                WHERE c.receipt_id=ANY(s.receipt_ids) AND c.reason IS NOT NULL) THEN 'Returned'
             WHEN s.supplement IS NOT NULL AND d.status IS DISTINCT FROM 'Approved' THEN 'InReview'
             ELSE 'Submitted' END AS status
    FROM (SELECT DISTINCT ON (expense_id) * FROM settlements ORDER BY expense_id,id DESC) s
    LEFT JOIN evidence_decisions d ON d.id=s.supplement
    LEFT JOIN journal_entries e ON e.expense_id=s.expense_id AND e.reverses_entry_id IS NULL;

-- The original hold remains immutable. The extra portion is held only while
-- the approved supplement applies to the current, unreturned settlement.
CREATE VIEW effective_reservations WITH (security_invoker=true) AS
    SELECT h.org_id,h.expense_id,h.line_id,h.cancelled_at,
           CASE WHEN s.status='Submitted' AND s.supplement IS NOT NULL THEN s.actual ELSE h.amount END AS amount
    FROM budget_reservations h LEFT JOIN settlement_state s USING(expense_id);

CREATE OR REPLACE VIEW budget_positions WITH (security_invoker=true) AS
    SELECT l.*,a.proposed AS allocated,
       coalesce((SELECT sum(j.debit-j.credit) FROM journal_lines j WHERE j.budget_line_id=l.id),0)::bigint AS spent,
       coalesce((SELECT sum(h.amount) FROM effective_reservations h WHERE h.line_id=l.id AND h.cancelled_at IS NULL
           AND NOT EXISTS (SELECT FROM journal_entries e WHERE e.org_id=h.org_id
               AND e.expense_id=h.expense_id AND e.reverses_entry_id IS NULL)),0)::bigint AS reserved
    FROM budget_lines l
    JOIN LATERAL (
        SELECT c.proposed FROM budget_changes c JOIN budgets b USING(version_id)
        WHERE c.line_id=l.id ORDER BY b.revision DESC LIMIT 1
    ) a ON true;

-- Even a direct insert cannot consume a reservation without a complete set
-- of evidence. A reversal has its own exact inverse checks in 0007.
CREATE FUNCTION require_settlement() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    s settlement_state%ROWTYPE;
    author uuid;
    approved bigint;
BEGIN
    SELECT * INTO s FROM settlement_state WHERE expense_id=NEW.expense_id;
    SELECT v.created_by,x.amount INTO author,approved FROM expense_requests x
        JOIN document_versions v ON v.id=x.version_id WHERE x.id=NEW.expense_id;
    IF s.status IS DISTINCT FROM 'Submitted' OR author=NEW.created_by OR
        NOT EXISTS(SELECT FROM current_memberships m WHERE m.term_id=s.term_id
            AND m.user_id=NEW.created_by AND m.role='TREASURER') OR
        (approved<>s.actual AND btrim(s.reason)='') OR
        (approved<s.actual AND s.supplement IS NULL) OR
        (s.supplement IS NOT NULL AND NOT EXISTS(SELECT FROM document_versions v JOIN documents d ON d.id=v.document_id
            WHERE v.id=s.supplement AND d.kind='supplement' AND v.created_by=author)) OR
        s.receipt_ids IS DISTINCT FROM (SELECT array_agg(id ORDER BY id) FROM receipts r
            WHERE r.expense_id=s.expense_id AND NOT EXISTS(SELECT FROM receipt_exclusions z WHERE z.receipt_id=r.id)
                AND NOT EXISTS(SELECT FROM receipt_checks c
                WHERE c.receipt_id=r.id AND c.reason IS NOT NULL)) OR
        (SELECT sum(amount) FROM receipts WHERE id=ANY(s.receipt_ids)) IS DISTINCT FROM s.actual::numeric OR
        (SELECT max(spent_on) FROM receipts WHERE id=ANY(s.receipt_ids)) IS DISTINCT FROM NEW.entry_date OR
        EXISTS(SELECT FROM receipt_state r WHERE r.id=ANY(s.receipt_ids) AND
            (r.spender<>author OR r.status NOT IN ('Confirmed','Lost') OR
                (r.status='Lost' AND NOT EXISTS(SELECT FROM documents d WHERE d.id=r.loss_id
                    AND d.kind='loss' AND d.created_by=author)))) OR
        EXISTS(SELECT FROM approval_steps a WHERE a.reviewer=NEW.created_by AND
            (a.version_id=s.supplement OR a.version_id=(SELECT version_id FROM expense_requests WHERE id=s.expense_id)
                OR a.version_id IN (SELECT version_id FROM receipt_losses WHERE receipt_id=ANY(s.receipt_ids)))) THEN
        RAISE EXCEPTION 'incomplete or unauthorized settlement' USING ERRCODE='23514', CONSTRAINT='settlement_required';
    END IF;
    PERFORM require_open_period(NEW.org_id,spent_on) FROM receipts WHERE id=ANY(s.receipt_ids);
    RETURN NEW;
END;
$$;
CREATE TRIGGER validate_settlement BEFORE INSERT ON journal_entries
    FOR EACH ROW WHEN (NEW.expense_id IS NOT NULL AND NEW.reverses_entry_id IS NULL)
    EXECUTE FUNCTION require_settlement();

CREATE FUNCTION require_settled_amount() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF (SELECT sum(debit-credit) FROM journal_lines WHERE entry_id=NEW.id AND budget_line_id IS NOT NULL)
        IS DISTINCT FROM (SELECT actual::numeric FROM settlement_state WHERE expense_id=NEW.expense_id) THEN
        RAISE EXCEPTION 'posted amount differs from settlement' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER posted_settlement AFTER INSERT ON journal_entries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.expense_id IS NOT NULL AND NEW.reverses_entry_id IS NULL)
    EXECUTE FUNCTION require_settled_amount();

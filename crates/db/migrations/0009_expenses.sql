-- Each request is one immutable submitted version. Resubmission gets a
-- fresh expense identity and two fresh decisions on the same document.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    ADD CHECK (kind IN ('plan','letter','other','settings','budget','expense')),
    ADD CHECK (kind<>'expense' OR matter='Ordinary');
ALTER TABLE budget_lines ADD UNIQUE (org_id,term_id,department_id,id);

CREATE TABLE expense_requests (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    department_id uuid NOT NULL,
    version_id uuid NOT NULL UNIQUE,
    line_id uuid NOT NULL,
    purpose text NOT NULL CHECK (length(btrim(purpose)) BETWEEN 1 AND 500),
    planned_on date NOT NULL CHECK (planned_on BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
    payment text NOT NULL CHECK (payment IN ('card','transfer','personal','advance')),
    disclosure text NOT NULL CHECK (length(btrim(disclosure)) BETWEEN 1 AND 300),
    items jsonb NOT NULL CHECK (jsonb_typeof(items)='array' AND jsonb_array_length(items) BETWEEN 1 AND 50),
    amount bigint NOT NULL CHECK (amount>0),
    quote_name text,
    quote_bytes bytea,
    CHECK ((quote_name IS NULL)=(quote_bytes IS NULL)),
    CHECK (length(btrim(quote_name)) BETWEEN 1 AND 160 AND octet_length(quote_bytes) BETWEEN 1 AND 104857600),
    UNIQUE(org_id,id,line_id,amount),
    FOREIGN KEY(org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id),
    FOREIGN KEY(org_id,term_id,department_id,line_id) REFERENCES budget_lines(org_id,term_id,department_id,id)
);
CREATE INDEX expense_department ON expense_requests(org_id,term_id,department_id,version_id DESC);
CREATE INDEX expense_line ON expense_requests(line_id);
CREATE TRIGGER retain_expenses BEFORE UPDATE OR DELETE OR TRUNCATE ON expense_requests
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();

CREATE FUNCTION check_expense_submission() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM document_versions v JOIN documents d ON d.id=v.document_id
        JOIN current_memberships m ON (m.org_id,m.term_id,m.user_id)=(v.org_id,v.term_id,v.created_by)
        WHERE v.id=NEW.version_id AND d.kind='expense' AND v.created_by=d.created_by
          AND v.author_role IN ('DEPT_LEAD','TREASURER') AND v.author_role=m.role
          AND m.department_id=v.department_id AND v.department_id=NEW.department_id
    ) OR NOT EXISTS (SELECT FROM budget_positions WHERE id=NEW.line_id
        AND allocated-spent-reserved>=NEW.amount) OR
        (SELECT sum((i->>'quantity')::numeric*(i->>'unit_price')::numeric)
         FROM jsonb_array_elements(NEW.items) i) IS DISTINCT FROM NEW.amount::numeric THEN
        RAISE EXCEPTION 'invalid expense submission' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER verify_expense_submission BEFORE INSERT ON expense_requests
    FOR EACH ROW EXECUTE FUNCTION check_expense_submission();

-- An expense may be posted only after its approved amount was reserved.
ALTER TABLE budget_reservations ADD UNIQUE (org_id,expense_id),
    ADD FOREIGN KEY(org_id,expense_id,line_id,amount) REFERENCES expense_requests(org_id,id,line_id,amount);
ALTER TABLE journal_entries ADD FOREIGN KEY(org_id,expense_id)
    REFERENCES budget_reservations(org_id,expense_id);
CREATE TRIGGER retain_reservations BEFORE UPDATE OR DELETE OR TRUNCATE ON budget_reservations
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();

CREATE FUNCTION verify_expense_reservation() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    PERFORM 1 FROM budget_lines WHERE id=NEW.line_id FOR NO KEY UPDATE;
    IF NEW.cancelled_at IS NOT NULL OR NOT EXISTS (
        SELECT FROM expense_requests x JOIN document_versions v ON v.id=x.version_id
        JOIN current_memberships a ON (a.org_id,a.term_id,a.user_id)=(v.org_id,v.term_id,v.created_by)
        JOIN budget_positions p ON p.id=x.line_id
        WHERE x.id=NEW.expense_id AND a.department_id=x.department_id AND a.role=v.author_role
          AND (x.org_id,x.line_id,x.amount)=(NEW.org_id,NEW.line_id,NEW.amount)
          AND p.allocated-p.spent-p.reserved>=x.amount
          AND NOT EXISTS(SELECT FROM document_versions n WHERE n.document_id=v.document_id AND n.number>v.number)
          AND (SELECT count(*) FROM approval_steps s
               JOIN current_memberships m ON (m.org_id,m.term_id,m.user_id)=(s.org_id,s.term_id,s.reviewer)
               LEFT JOIN delegations g ON g.id=s.delegation_id
               WHERE s.version_id=v.id AND s.round=1 AND s.decision='Approved'
                 AND s.kind IN ('President','VicePresident') AND s.reviewer<>v.created_by
                 AND ((s.delegation_id IS NULL AND upper(s.kind)=replace(m.role,'_',''))
                      OR (m.role='TREASURER' AND g.delegate=s.reviewer
                          AND replace(g.entry->>'office','_','')=upper(s.kind)))
                 AND NOT EXISTS (SELECT FROM document_conflicts c
                    WHERE c.document_id=v.document_id AND c.user_id=s.reviewer))=2
    ) THEN
        RAISE EXCEPTION 'expense requires available funds and joint approval' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER verify_expense_before_hold BEFORE INSERT ON budget_reservations
    FOR EACH ROW EXECUTE FUNCTION verify_expense_reservation();

-- A journal entry referencing a reservation cannot silently release it by
-- posting against an unrelated line, or by omitting its budget allocation.
CREATE FUNCTION match_expense_posting() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM budget_reservations h JOIN journal_lines j ON j.budget_line_id=h.line_id
        WHERE h.expense_id=NEW.expense_id AND j.entry_id=NEW.id
    ) OR EXISTS (
        SELECT FROM journal_lines j JOIN budget_reservations h ON h.expense_id=NEW.expense_id
        WHERE j.entry_id=NEW.id AND j.budget_line_id<>h.line_id
    ) THEN
        RAISE EXCEPTION 'expense budget mismatch' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER expense_posting AFTER INSERT ON journal_entries DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.expense_id IS NOT NULL) EXECUTE FUNCTION match_expense_posting();

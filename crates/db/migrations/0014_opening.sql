-- One opening approval per organization, even if the term changes.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    ADD CHECK (kind IN ('plan','letter','other','settings','budget','expense','loss','supplement','closing','opening')),
    ADD CHECK (kind<>'opening' OR matter='Ordinary');
ALTER TABLE accounts DROP CONSTRAINT accounts_kind_check,
    ADD CHECK (kind IN ('asset','liability','equity','income','expense')),
    ADD CHECK (kind<>'equity' OR code='council.opening');

CREATE TABLE opening_requests (
    version_id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    payload jsonb NOT NULL CHECK(jsonb_typeof(payload->'rows')='array'),
    UNIQUE(org_id,term_id,version_id),
    FOREIGN KEY(org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id)
);
CREATE TABLE ledger_starts (
    org_id uuid PRIMARY KEY REFERENCES orgs(id),
    term_id uuid,
    version_id uuid UNIQUE,
    starts_on date NOT NULL CHECK(isfinite(starts_on)),
    initial bigint NOT NULL CHECK(initial>=0),
    last_seq bigint NOT NULL CHECK(last_seq>=0),
    FOREIGN KEY(org_id,term_id,version_id) REFERENCES opening_requests(org_id,term_id,version_id)
);
-- Preserve existing books without creating approvals or changing any prior hash.
INSERT INTO ledger_starts(org_id,starts_on,initial,last_seq)
SELECT org_id,DATE '0001-01-01',0,0 FROM journal_entries
UNION SELECT org_id,DATE '0001-01-01',0,0 FROM period_closings;
CREATE TRIGGER opening_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON opening_requests
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER start_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON ledger_starts
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

CREATE FUNCTION validate_ledger_start() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    PERFORM journal_head_locked(NEW.org_id);
    IF EXISTS (SELECT FROM journal_entries WHERE org_id=NEW.org_id)
       OR EXISTS (SELECT FROM period_closings WHERE org_id=NEW.org_id)
       OR NOT EXISTS (
        SELECT FROM opening_requests r JOIN document_versions v ON v.id=r.version_id
        JOIN documents d ON d.id=v.document_id
        JOIN approval_steps a ON a.version_id=v.id AND a.round=1 AND a.position=1
        JOIN approval_steps b ON b.version_id=v.id AND b.round=1 AND b.position=2
        WHERE r.org_id=NEW.org_id AND r.term_id=NEW.term_id AND r.version_id=NEW.version_id
          AND d.kind='opening' AND v.author_role='TREASURER'
          AND a.kind='President' AND b.kind='VicePresident'
          AND a.decision='Approved' AND b.decision='Approved'
          AND a.reviewer<>b.reviewer AND a.reviewer<>v.created_by AND b.reviewer<>v.created_by
          AND r.payload->>'date'=NEW.starts_on::text AND r.payload->>'initial'=NEW.initial::text
          AND jsonb_array_length(r.payload->'rows')+(NEW.initial>0)::int=NEW.last_seq)
    THEN
        RAISE EXCEPTION 'invalid ledger start' USING ERRCODE='23514',CONSTRAINT='ledger_start';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER validate_start BEFORE INSERT ON ledger_starts
    FOR EACH ROW EXECUTE FUNCTION validate_ledger_start();

CREATE FUNCTION require_ledger_start() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    s ledger_starts%ROWTYPE;
BEGIN
    SELECT * INTO s FROM ledger_starts WHERE org_id=NEW.org_id;
    IF NOT FOUND THEN
        -- Low-level DB tests and bootstrap by the owner retain the journal primitive.
        IF NOT pg_has_role(current_user,(SELECT relowner FROM pg_class WHERE oid=TG_RELID),'USAGE') THEN
            RAISE EXCEPTION 'unopened journal' USING ERRCODE='23514',CONSTRAINT='ledger_start';
        END IF;
    ELSIF NEW.entry_date < s.starts_on OR
        (s.initial>0 AND EXISTS(SELECT FROM journal_entries WHERE id=NEW.reverses_entry_id AND seq=1))
    THEN
        RAISE EXCEPTION 'before opening or reversal of opening balance' USING ERRCODE='23514',CONSTRAINT='ledger_start';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER verify_start BEFORE INSERT ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION require_ledger_start();

-- Historical rows retain their importing term, including prior-semester dates.
CREATE OR REPLACE VIEW ledger_scope WITH (security_invoker=true) AS
    SELECT e.id,e.org_id,e.expense_id,
        coalesce(x.term_id,s.term_id,(SELECT t.id FROM terms t
            WHERE t.org_id=e.org_id AND coalesce(o.entry_date,e.entry_date) BETWEEN t.starts_on AND t.ends_on
            ORDER BY t.starts_on DESC,t.id DESC LIMIT 1)) AS term_id
    FROM journal_entries e
    LEFT JOIN journal_entries o ON o.id=e.reverses_entry_id
    LEFT JOIN ledger_starts s ON s.org_id=e.org_id AND coalesce(o.seq,e.seq)<=s.last_seq
    LEFT JOIN expense_requests x ON x.id=e.expense_id;

CREATE OR REPLACE VIEW ledger_amounts WITH (security_invoker=true) AS
    WITH amounts AS (
        SELECT e.id,e.org_id,e.entry_date,e.seq,
            coalesce(sum(l.credit-l.debit) FILTER(WHERE a.kind='income'),0) AS income,
            coalesce(sum(l.debit-l.credit) FILTER(WHERE a.kind='expense'),0) AS expense,
            coalesce(sum(l.credit-l.debit) FILTER(WHERE a.kind='equity'),0) AS carried
        FROM journal_entries e JOIN journal_lines l ON l.entry_id=e.id
        JOIN accounts a ON a.id=l.account_id GROUP BY e.id
    )
    SELECT id,org_id,entry_date,seq,income,expense,sum(income-expense+carried) OVER (PARTITION BY org_id ORDER BY entry_date,seq
        ROWS UNBOUNDED PRECEDING) AS balance FROM amounts;

-- Carry-in affects the book balance but must not require a matching deposit.
CREATE OR REPLACE VIEW bank_postings WITH (security_invoker=true) AS
    SELECT e.org_id,s.term_id,e.id,e.seq,e.entry_date,e.description,sum(l.debit-l.credit) AS delta
    FROM journal_entries e
    JOIN ledger_scope s ON s.id=e.id
    JOIN journal_lines l ON l.entry_id=e.id
    JOIN accounts a ON a.id=l.account_id
    WHERE a.kind='asset' AND a.code='council.bank'
      AND NOT EXISTS(SELECT FROM ledger_starts s WHERE s.org_id=e.org_id AND s.initial>0 AND e.seq=1)
    GROUP BY e.id,s.term_id HAVING sum(l.debit-l.credit)<>0;

CREATE OR REPLACE VIEW bank_results WITH (security_invoker=true) AS
    SELECT b.id,b.org_id,b.term_id,b.month_start,b.created_by,b.revision,b.updated_at,
           b.closing_balance,m.book,b.closing_balance-m.book AS difference,
           jsonb_array_length(b.movements) AS total,x.paired,x.noted,x.pending,
           m.unpaired,(p.org_id IS NOT NULL) AS closed
    FROM bank_current b
    LEFT JOIN period_closings p ON p.org_id=b.org_id AND p.month_start=b.month_start
    CROSS JOIN LATERAL (
        SELECT count(*) FILTER (WHERE j->>'entry' IS NOT NULL) AS paired,
               count(*) FILTER (WHERE j->>'kind'='missing') AS noted,
               count(*) FILTER (WHERE j='null'::jsonb) AS pending
        FROM jsonb_array_elements(b.links) j
    ) x
    CROSS JOIN LATERAL (
        SELECT coalesce(sum(t.delta),0) + coalesce((SELECT s.initial FROM ledger_starts s
                WHERE s.org_id=b.org_id AND s.starts_on<b.month_start+interval '1 month'),0) AS book,
               count(*) FILTER (WHERE t.entry_date>=b.month_start AND NOT EXISTS
                 (SELECT FROM bank_pairs k WHERE k.org_id=t.org_id AND k.entry_id=t.id)) AS unpaired
        FROM bank_postings t
        WHERE t.org_id=b.org_id AND t.entry_date<b.month_start+interval '1 month'
    ) m;

CREATE FUNCTION verify_opening_total() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF (SELECT count(*) FROM journal_entries WHERE org_id=NEW.org_id AND seq<=NEW.last_seq)<>NEW.last_seq
       OR (SELECT coalesce(sum(l.debit-l.credit),0) FROM journal_entries e
           JOIN journal_lines l ON l.entry_id=e.id JOIN accounts a ON a.id=l.account_id
           WHERE e.org_id=NEW.org_id AND e.seq<=NEW.last_seq AND a.code='council.bank')
          IS DISTINCT FROM (SELECT (payload->>'verified')::bigint FROM opening_requests WHERE version_id=NEW.version_id)
    THEN
        RAISE EXCEPTION 'incomplete ledger opening' USING ERRCODE='23514',CONSTRAINT='opening_total';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER opening_total AFTER INSERT ON ledger_starts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION verify_opening_total();

-- Keep monthly statements and every matching revision. Only mapped rows
-- are kept. Replacing a statement never mutates the earlier submission.
CREATE TABLE bank_statements (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id)=7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    month_start date NOT NULL CHECK (isfinite(month_start) AND extract(day FROM month_start)=1),
    bank text NOT NULL CHECK (length(bank) BETWEEN 1 AND 40),
    mapping jsonb NOT NULL CHECK (jsonb_typeof(mapping)='object'),
    movements jsonb NOT NULL CHECK (jsonb_typeof(movements)='array' AND jsonb_array_length(movements) BETWEEN 1 AND 2000),
    closing_balance bigint NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(org_id,term_id,id),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX bank_period ON bank_statements(org_id,month_start,created_at DESC,id DESC);
CREATE TABLE reconciliations (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    statement_id uuid NOT NULL,
    revision integer NOT NULL CHECK(revision>0),
    links jsonb NOT NULL CHECK(jsonb_typeof(links)='array'),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(statement_id,revision),
    FOREIGN KEY(org_id,term_id,statement_id) REFERENCES bank_statements(org_id,term_id,id),
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id)
);
CREATE TRIGGER bank_statement_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON bank_statements
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER reconciliation_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON reconciliations
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

-- This is the actual deposit account, not revenue less expenses. Advance
-- and personal payment postings do not touch this account.
CREATE VIEW bank_postings WITH (security_invoker=true) AS
    SELECT e.org_id,s.term_id,e.id,e.seq,e.entry_date,e.description,sum(l.debit-l.credit) AS delta
    FROM journal_entries e
    JOIN ledger_scope s ON s.id=e.id
    JOIN journal_lines l ON l.entry_id=e.id
    JOIN accounts a ON a.id=l.account_id
    WHERE a.kind='asset' AND a.code='council.bank'
    GROUP BY e.id,s.term_id HAVING sum(l.debit-l.credit)<>0;

CREATE VIEW bank_current WITH (security_invoker=true) AS
    SELECT DISTINCT ON (b.org_id,b.month_start) b.*,h.revision,h.links,h.created_at AS updated_at
    FROM bank_statements b
    JOIN LATERAL (SELECT revision,links,created_at FROM reconciliations
                  WHERE statement_id=b.id ORDER BY revision DESC LIMIT 1) h ON true
    ORDER BY b.org_id,b.month_start,b.created_at DESC,b.id DESC;

CREATE VIEW bank_pairs WITH (security_invoker=true) AS
    SELECT c.org_id,c.id AS statement_id,(j->>'entry')::uuid AS entry_id
    FROM bank_current c CROSS JOIN LATERAL jsonb_array_elements(c.links) j
    WHERE j->>'entry' IS NOT NULL;

-- Compute against live postings. Backdated and reversing entries must
-- invalidate a previously balanced result even without a new upload.
CREATE VIEW bank_results WITH (security_invoker=true) AS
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
        SELECT coalesce(sum(t.delta),0) AS book,
               count(*) FILTER (WHERE t.entry_date>=b.month_start AND NOT EXISTS
                 (SELECT FROM bank_pairs k WHERE k.org_id=t.org_id AND k.entry_id=t.id)) AS unpaired
        FROM bank_postings t
        WHERE t.org_id=b.org_id AND t.entry_date<b.month_start+interval '1 month'
    ) m;

-- journal_close already owns the organization lock. Check the live figures
-- again before a recorded reconciliation can be sealed.
CREATE FUNCTION check_bank_close() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF EXISTS (SELECT FROM bank_results WHERE org_id=NEW.org_id AND month_start=NEW.month_start
               AND (difference<>0 OR pending<>0 OR unpaired<>0)) THEN
        RAISE EXCEPTION 'unresolved bank reconciliation' USING ERRCODE='23514',CONSTRAINT='bank_reconciliation';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER require_bank_balance BEFORE INSERT ON period_closings
    FOR EACH ROW EXECUTE FUNCTION check_bank_close();

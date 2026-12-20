-- One budget per semester in a term. Only approved revisions affect balances.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    ADD CHECK (kind IN ('plan','letter','other','settings','budget'));

-- Stable identities survive amendments. A proposed line has no public balance
-- until the first approved allocation. A rejected name may be reused.
CREATE TABLE budget_lines (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    semester smallint NOT NULL CHECK (semester IN (1,2)),
    department_id uuid NOT NULL,
    name text NOT NULL CHECK (name=btrim(name) AND length(name) BETWEEN 1 AND 60),
    UNIQUE (org_id,id),
    UNIQUE (org_id,term_id,semester,id),
    UNIQUE (org_id,term_id,semester,department_id,name),
    FOREIGN KEY (org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id)
);
ALTER TABLE journal_lines ADD FOREIGN KEY (org_id,budget_line_id) REFERENCES budget_lines(org_id,id);
CREATE INDEX journal_budget ON journal_lines(budget_line_id) WHERE budget_line_id IS NOT NULL;

CREATE TABLE budget_proposals (
    version_id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    semester smallint NOT NULL CHECK (semester IN (1,2)),
    base_revision integer NOT NULL CHECK (base_revision>=0),
    write_xid xid8 NOT NULL DEFAULT pg_current_xact_id(),
    reason text NOT NULL CHECK (length(btrim(reason)) BETWEEN 1 AND 500),
    UNIQUE (org_id,term_id,semester,version_id),
    FOREIGN KEY (org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id)
);
CREATE TABLE budget_changes (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    semester smallint NOT NULL,
    version_id uuid NOT NULL,
    line_id uuid NOT NULL,
    previous bigint NOT NULL CHECK (previous>=0),
    proposed bigint NOT NULL CHECK (proposed>=0 AND proposed<>previous),
    PRIMARY KEY(version_id,line_id),
    FOREIGN KEY (org_id,term_id,semester,version_id)
        REFERENCES budget_proposals(org_id,term_id,semester,version_id),
    FOREIGN KEY (org_id,term_id,semester,line_id)
        REFERENCES budget_lines(org_id,term_id,semester,id)
);
CREATE INDEX budget_change_history ON budget_changes(line_id,version_id);
CREATE TABLE budgets (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    semester smallint NOT NULL,
    revision integer NOT NULL CHECK (revision>0),
    version_id uuid NOT NULL UNIQUE,
    approved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(org_id,term_id,semester,revision),
    FOREIGN KEY (org_id,term_id,semester,version_id)
        REFERENCES budget_proposals(org_id,term_id,semester,version_id)
);

-- The expense workflow will supply reservations on final expense approval.
-- Once the original is posted the reservation stays released, even after reversal.
CREATE TABLE budget_reservations (
    expense_id uuid PRIMARY KEY CHECK (uuid_extract_version(expense_id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    line_id uuid NOT NULL,
    amount bigint NOT NULL CHECK (amount>0),
    cancelled_at timestamptz,
    FOREIGN KEY (org_id,line_id) REFERENCES budget_lines(org_id,id)
);
CREATE INDEX budget_held ON budget_reservations(line_id) WHERE cancelled_at IS NULL;

CREATE VIEW budget_positions WITH (security_invoker=true) AS
    SELECT l.*,a.proposed AS allocated,
       coalesce((SELECT sum(j.debit-j.credit) FROM journal_lines j WHERE j.budget_line_id=l.id),0)::bigint AS spent,
       coalesce((SELECT sum(h.amount) FROM budget_reservations h WHERE h.line_id=l.id AND h.cancelled_at IS NULL
           AND NOT EXISTS (SELECT FROM journal_entries e WHERE e.org_id=h.org_id
               AND e.expense_id=h.expense_id AND e.reverses_entry_id IS NULL)),0)::bigint AS reserved
    FROM budget_lines l
    JOIN LATERAL (
        SELECT c.proposed FROM budget_changes c JOIN budgets b USING(version_id)
        WHERE c.line_id=l.id ORDER BY b.revision DESC LIMIT 1
    ) a ON true;

CREATE TRIGGER retain_budget_lines BEFORE UPDATE OR DELETE OR TRUNCATE ON budget_lines
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER retain_budget_proposals BEFORE UPDATE OR DELETE OR TRUNCATE ON budget_proposals
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER retain_budget_changes BEFORE UPDATE OR DELETE OR TRUNCATE ON budget_changes
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER retain_budgets BEFORE UPDATE OR DELETE OR TRUNCATE ON budgets
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();

-- Proposals are frozen before the first decision. Never append another change
-- to a signed version or to an already published application.
CREATE FUNCTION check_budget_change() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    PERFORM 1 FROM budget_proposals WHERE version_id=NEW.version_id AND write_xid=pg_current_xact_id();
    IF NOT FOUND OR EXISTS (SELECT FROM approval_steps WHERE version_id=NEW.version_id AND decision<>'Pending') THEN
        RAISE EXCEPTION 'signed budget is immutable' USING ERRCODE='42501';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER check_budget_changes BEFORE INSERT ON budget_changes
    FOR EACH ROW EXECUTE FUNCTION check_budget_change();

CREATE FUNCTION verify_budget_application() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM budget_proposals p
        JOIN document_versions v ON v.id=p.version_id
        JOIN documents d ON d.id=v.document_id
        JOIN current_memberships author ON (author.org_id,author.term_id,author.user_id)=(v.org_id,v.term_id,v.created_by)
        JOIN departments dept ON dept.id=author.department_id
        WHERE p.version_id=NEW.version_id AND d.kind='budget' AND d.matter='Ordinary'
          AND author.department_id=v.department_id AND author.role=v.author_role
          AND (author.role='TREASURER' OR (author.role='DEPT_LEAD' AND dept.name='기획부'))
          AND p.base_revision+1=NEW.revision
          AND p.base_revision=coalesce((SELECT max(revision) FROM budgets b
              WHERE (b.org_id,b.term_id,b.semester)=(p.org_id,p.term_id,p.semester)),0)
          AND EXISTS (SELECT FROM budget_changes WHERE version_id=p.version_id)
          AND (SELECT count(*) FROM approval_steps s
                JOIN current_memberships m ON (m.org_id,m.term_id,m.user_id)=(s.org_id,s.term_id,s.reviewer)
                LEFT JOIN delegations g ON g.id=s.delegation_id
                WHERE s.version_id=v.id AND s.round=1 AND s.decision='Approved'
                  AND s.kind IN ('President','VicePresident') AND s.reviewer<>v.created_by
                  AND ((s.delegation_id IS NULL AND upper(s.kind)=replace(m.role,'_',''))
                    OR (m.role='TREASURER' AND g.delegate=s.reviewer
                        AND replace(g.entry->>'office','_','')=upper(s.kind)))
                  AND NOT EXISTS (SELECT FROM document_conflicts c
                        WHERE c.document_id=d.id AND c.user_id=s.reviewer))=2
    ) THEN
        RAISE EXCEPTION 'budget requires both approvals and the current revision' USING ERRCODE='23514';
    END IF;
    PERFORM 1 FROM budget_lines WHERE (org_id,term_id,semester)=(NEW.org_id,NEW.term_id,NEW.semester)
        ORDER BY id FOR NO KEY UPDATE;
    IF EXISTS (SELECT FROM budget_changes c LEFT JOIN budget_positions p ON p.id=c.line_id
        WHERE c.version_id=NEW.version_id AND (c.previous<>coalesce(p.allocated,0)
            OR c.proposed<coalesce(p.spent,0)::numeric+coalesce(p.reserved,0))) OR
       (SELECT coalesce(sum(allocated),0) FROM budget_positions
        WHERE (org_id,term_id,semester)=(NEW.org_id,NEW.term_id,NEW.semester))+
       (SELECT sum(proposed-previous) FROM budget_changes WHERE version_id=NEW.version_id)>9223372036854775807 THEN
        RAISE EXCEPTION 'invalid budget balance' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER require_budget_approval BEFORE INSERT ON budgets
    FOR EACH ROW EXECUTE FUNCTION verify_budget_application();

-- Reservations and postings share the line lock with final approval. Check
-- after all lines of a posting exist, including paired reversal entries.
CREATE FUNCTION require_budget_balance() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    target uuid;
BEGIN
    IF TG_TABLE_NAME='journal_lines' THEN
        target:=NEW.budget_line_id;
    ELSE
        target:=NEW.line_id;
    END IF;
    PERFORM 1 FROM budget_lines WHERE id=target FOR NO KEY UPDATE;
    IF NOT EXISTS (SELECT FROM budget_positions WHERE id=target AND spent>=0
            AND allocated>=spent::numeric+reserved) THEN
        RAISE EXCEPTION 'insufficient approved budget' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER check_reserved_budget AFTER INSERT OR UPDATE ON budget_reservations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION require_budget_balance();
CREATE CONSTRAINT TRIGGER check_posted_budget AFTER INSERT ON journal_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.budget_line_id IS NOT NULL)
    EXECUTE FUNCTION require_budget_balance();

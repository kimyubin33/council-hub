-- PLAN 20.4. The hash payload is defined only in core-accounting.
CREATE TABLE accounts (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    code text NOT NULL CHECK (code=btrim(code) AND code<>''),
    name text NOT NULL CHECK (btrim(name)<>''),
    kind text NOT NULL CHECK (kind IN ('asset','liability','income','expense')),
    UNIQUE (org_id, code),
    UNIQUE (org_id, id)
);

CREATE TABLE journal_entries (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    seq bigint NOT NULL CHECK (seq>0),
    entry_date date NOT NULL CHECK (entry_date BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
    description text NOT NULL CHECK (description ~ '[^[:space:]]'),
    -- These two business keys (expense and line budget) get their foreign
    -- keys when the budget and expense tables are introduced.
    expense_id uuid CHECK (expense_id IS NULL OR uuid_extract_version(expense_id) IS NOT DISTINCT FROM 7),
    reverses_entry_id uuid UNIQUE,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp() CHECK (isfinite(created_at)),
    prev_hash bytea NOT NULL CHECK (octet_length(prev_hash)=32),
    hash bytea NOT NULL CHECK (octet_length(hash)=32),
    -- Set by the trigger. Even a balanced pair cannot be added after commit.
    write_xid xid8 NOT NULL,
    UNIQUE (org_id, id),
    UNIQUE (org_id, seq),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id),
    FOREIGN KEY (org_id, reverses_entry_id) REFERENCES journal_entries(org_id, id)
);
CREATE UNIQUE INDEX journal_one_expense ON journal_entries(org_id, expense_id)
    WHERE expense_id IS NOT NULL AND reverses_entry_id IS NULL;
CREATE INDEX journal_dates ON journal_entries(org_id, entry_date, seq);

CREATE TABLE journal_lines (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    entry_id uuid NOT NULL,
    account_id uuid NOT NULL,
    budget_line_id uuid CHECK (budget_line_id IS NULL OR uuid_extract_version(budget_line_id) IS NOT DISTINCT FROM 7),
    debit bigint NOT NULL DEFAULT 0 CHECK (debit>=0),
    credit bigint NOT NULL DEFAULT 0 CHECK (credit>=0),
    CHECK ((debit=0) <> (credit=0)),
    FOREIGN KEY (org_id, entry_id) REFERENCES journal_entries(org_id, id),
    FOREIGN KEY (org_id, account_id) REFERENCES accounts(org_id, id)
);
CREATE INDEX journal_entry_lines ON journal_lines(entry_id, id);
CREATE INDEX journal_account_lines ON journal_lines(org_id, account_id, entry_id);

-- A row represents the final lock, not a request awaiting approval.
CREATE TABLE period_closings (
    id uuid NOT NULL UNIQUE DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL REFERENCES orgs(id),
    month_start date NOT NULL CHECK (isfinite(month_start) AND extract(day FROM month_start)=1),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    seal_seq bigint NOT NULL CHECK (seal_seq>=0),
    seal_hash bytea NOT NULL CHECK (octet_length(seal_hash)=32),
    PRIMARY KEY (org_id, month_start),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id)
);

CREATE FUNCTION forbid_journal_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION '% is append-only', TG_TABLE_NAME USING ERRCODE='42501';
END;
$$;
REVOKE UPDATE, DELETE, TRUNCATE ON journal_entries, journal_lines, period_closings FROM PUBLIC;
CREATE TRIGGER journal_entries_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON journal_entries
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER journal_lines_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON journal_lines
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER period_closings_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON period_closings
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

-- Both posting and closing serialize here, including the first entry.
-- Touching the lock row also forces a stale repeatable-read writer to retry.
-- No sequence is consumed by a rollback or ON CONFLICT DO NOTHING.
CREATE TABLE journal_writers (org_id uuid PRIMARY KEY REFERENCES orgs(id));
CREATE FUNCTION journal_head_locked(tenant uuid, OUT last_seq bigint, OUT last_hash bytea)
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    INSERT INTO journal_writers(org_id) VALUES (tenant)
        ON CONFLICT (org_id) DO UPDATE SET org_id=EXCLUDED.org_id;
    SELECT seq, hash INTO last_seq, last_hash FROM journal_entries
        WHERE org_id=tenant ORDER BY seq DESC LIMIT 1;
    IF NOT FOUND THEN
        last_seq := 0;
        last_hash := decode(repeat('00',32),'hex');
    END IF;
END;
$$;

CREATE FUNCTION require_open_period(tenant uuid, posted_on date) RETURNS void
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF EXISTS (SELECT FROM period_closings
        WHERE org_id=tenant AND month_start=date_trunc('month',posted_on::timestamp)::date) THEN
        RAISE EXCEPTION 'journal month is closed' USING ERRCODE='23514', CONSTRAINT='journal_open_period';
    END IF;
END;
$$;

CREATE FUNCTION prepare_journal_entry() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    head record;
BEGIN
    SELECT * INTO head FROM journal_head_locked(NEW.org_id);
    PERFORM require_open_period(NEW.org_id, NEW.entry_date);
    IF (NEW.seq IS NOT NULL AND NEW.seq<>head.last_seq+1)
        OR (NEW.prev_hash IS NOT NULL AND NEW.prev_hash<>head.last_hash) THEN
        RAISE EXCEPTION 'stale journal head' USING ERRCODE='23514', CONSTRAINT='journal_continuity';
    END IF;
    NEW.seq := head.last_seq + 1;
    NEW.prev_hash := head.last_hash;
    NEW.write_xid := pg_current_xact_id();
    IF NEW.reverses_entry_id IS NOT NULL AND NOT EXISTS (
        SELECT FROM journal_entries e WHERE e.org_id=NEW.org_id AND e.id=NEW.reverses_entry_id
            AND e.reverses_entry_id IS NULL AND e.entry_date<=NEW.entry_date
            AND e.expense_id IS NOT DISTINCT FROM NEW.expense_id
    ) THEN
        RAISE EXCEPTION 'invalid reversal' USING ERRCODE='23514', CONSTRAINT='journal_reversal';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER journal_prepare BEFORE INSERT ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION prepare_journal_entry();

CREATE FUNCTION prepare_period_closing() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    head record;
BEGIN
    SELECT * INTO head FROM journal_head_locked(NEW.org_id);
    IF (NEW.seal_seq IS NOT NULL AND NEW.seal_seq<>head.last_seq)
        OR (NEW.seal_hash IS NOT NULL AND NEW.seal_hash<>head.last_hash) THEN
        RAISE EXCEPTION 'stale journal seal' USING ERRCODE='23514', CONSTRAINT='journal_seal';
    END IF;
    NEW.seal_seq := head.last_seq;
    NEW.seal_hash := head.last_hash;
    RETURN NEW;
END;
$$;
CREATE TRIGGER journal_close BEFORE INSERT ON period_closings
    FOR EACH ROW EXECUTE FUNCTION prepare_period_closing();

CREATE FUNCTION prepare_journal_line() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    parent record;
BEGIN
    SELECT org_id, entry_date, write_xid INTO parent FROM journal_entries WHERE id=NEW.entry_id;
    IF NOT FOUND OR (NEW.org_id IS NOT NULL AND NEW.org_id<>parent.org_id) THEN
        RAISE EXCEPTION 'unknown journal entry' USING ERRCODE='23503';
    END IF;
    IF parent.write_xid<>pg_current_xact_id()
       OR EXISTS (SELECT FROM journal_entries WHERE reverses_entry_id=NEW.entry_id) THEN
        RAISE EXCEPTION 'journal entry already committed or reversed' USING ERRCODE='42501';
    END IF;
    NEW.org_id := parent.org_id;
    PERFORM require_open_period(parent.org_id, parent.entry_date);
    RETURN NEW;
END;
$$;
CREATE TRIGGER journal_line_prepare BEFORE INSERT ON journal_lines
    FOR EACH ROW EXECUTE FUNCTION prepare_journal_line();

-- A parent check catches entries with no lines. Line checks also cover
-- transactions that force checks early and then add further lines.
CREATE FUNCTION check_journal_balance() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    target uuid;
    original uuid;
    debits numeric;
    credits numeric;
BEGIN
    IF TG_TABLE_NAME='journal_entries' THEN
        target := NEW.id;
    ELSE
        target := NEW.entry_id;
    END IF;
    SELECT sum(debit),sum(credit) INTO debits,credits FROM journal_lines WHERE entry_id=target;
    IF debits IS NULL OR debits<>credits OR debits>9223372036854775807 THEN
        RAISE EXCEPTION 'unbalanced or empty journal entry' USING ERRCODE='23514', CONSTRAINT='journal_balance';
    END IF;
    SELECT reverses_entry_id INTO original FROM journal_entries WHERE id=target;
    IF original IS NOT NULL AND EXISTS (
        (SELECT account_id,budget_line_id,debit,credit FROM journal_lines WHERE entry_id=target
         EXCEPT ALL
         SELECT account_id,budget_line_id,credit,debit FROM journal_lines WHERE entry_id=original)
        UNION ALL
        (SELECT account_id,budget_line_id,credit,debit FROM journal_lines WHERE entry_id=original
         EXCEPT ALL
         SELECT account_id,budget_line_id,debit,credit FROM journal_lines WHERE entry_id=target)
    ) THEN
        RAISE EXCEPTION 'reversal must offset all original lines' USING ERRCODE='23514', CONSTRAINT='journal_reversal_lines';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER journal_balance_entry AFTER INSERT ON journal_entries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_journal_balance();
CREATE CONSTRAINT TRIGGER journal_balance_line AFTER INSERT ON journal_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_journal_balance();

-- Audit the final insert, never a speculative ON CONFLICT attempt. The audit
-- event rolls back with the journal if any deferred constraint later fails.
CREATE FUNCTION audit_journal_insert() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF TG_TABLE_NAME='journal_entries' THEN
        INSERT INTO audit_log(org_id,created_by,action,target_type,target_id,after_state)
        VALUES (NEW.org_id, NEW.created_by,
            CASE WHEN NEW.reverses_entry_id IS NULL THEN 'JOURNAL_POST' ELSE 'JOURNAL_REVERSE' END,
            'journal_entry', NEW.id,
            jsonb_build_object('seq',NEW.seq,'hash',encode(NEW.hash,'hex'),
                'reverses_entry_id',NEW.reverses_entry_id,'expense_id',NEW.expense_id));
    ELSE
        INSERT INTO audit_log(org_id,created_by,action,target_type,target_id,after_state)
        VALUES (NEW.org_id, NEW.created_by, 'PERIOD_CLOSE', 'period_closing', NEW.id,
            jsonb_build_object('month_start',NEW.month_start,'seal_seq',NEW.seal_seq,
                'seal_hash',encode(NEW.seal_hash,'hex')));
    END IF;
    RETURN NULL;
END;
$$;
CREATE TRIGGER journal_entry_audit AFTER INSERT ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION audit_journal_insert();
CREATE TRIGGER period_closing_audit AFTER INSERT ON period_closings
    FOR EACH ROW EXECUTE FUNCTION audit_journal_insert();

-- A submitted closing binds both signatures to one exact review snapshot.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    ADD CHECK (kind IN ('plan','letter','other','settings','budget','expense','loss','supplement','closing')),
    ADD CHECK (kind<>'closing' OR matter='Ordinary');
ALTER TABLE notifications DROP CONSTRAINT notifications_kind_check,
    ADD CHECK (kind IN ('requested','reminder','approved','rejected','archive'));

CREATE TABLE closing_requests (
    version_id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    month_start date NOT NULL CHECK(isfinite(month_start) AND extract(day FROM month_start)=1),
    snapshot jsonb NOT NULL CHECK(jsonb_typeof(snapshot)='object'),
    advance_reason text CHECK(length(btrim(advance_reason)) BETWEEN 1 AND 500),
    UNIQUE(org_id,term_id,version_id),
    FOREIGN KEY(org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id)
);
CREATE INDEX closing_by_month ON closing_requests(org_id,term_id,month_start);
ALTER TABLE period_closings ADD COLUMN approval_version uuid UNIQUE REFERENCES closing_requests(version_id);
CREATE TABLE closing_archives (
    version_id uuid PRIMARY KEY REFERENCES period_closings(approval_version),
    payload bytea NOT NULL CHECK(octet_length(payload)>0),
    digest bytea NOT NULL CHECK(digest=sha256(payload)),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER closing_request_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON closing_requests
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();
CREATE TRIGGER closing_archive_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON closing_archives
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_journal_mutation();

-- A receipt is accounted for only once the corresponding settlement is posted.
-- Rejected/duplicate evidence cannot replace an actual verified receipt.
CREATE VIEW closing_obligations WITH (security_invoker=true) AS
    SELECT r.org_id,r.term_id,r.spent_on AS day,r.id,'receipt' AS kind
    FROM receipt_state r LEFT JOIN settlement_state s ON s.expense_id=r.expense_id
    WHERE r.status NOT IN ('Excluded','Mismatch')
      AND (r.status NOT IN ('Confirmed','Lost') OR s.status IS DISTINCT FROM 'Posted'
        OR NOT (r.id=ANY(s.receipt_ids)))
    UNION ALL
    SELECT x.org_id,x.term_id,x.planned_on,x.id,
        CASE WHEN x.payment='advance' THEN 'advance' ELSE 'expense' END
    FROM expense_requests x JOIN budget_reservations h ON h.expense_id=x.id
    WHERE h.cancelled_at IS NULL AND NOT EXISTS
        (SELECT FROM journal_entries e WHERE e.expense_id=x.id AND e.reverses_entry_id IS NULL);

CREATE FUNCTION validate_month_approval() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE
    req closing_requests%ROWTYPE;
BEGIN
    IF NEW.approval_version IS NULL THEN
        -- Historical owner-only imports and DB-only journals retain the original primitive.
        IF NOT pg_has_role(current_user,(SELECT relowner FROM pg_class WHERE oid=TG_RELID),'USAGE') THEN
            RAISE EXCEPTION 'monthly approval required' USING ERRCODE='23514';
        END IF;
        RETURN NEW;
    END IF;
    SELECT * INTO STRICT req FROM closing_requests WHERE version_id=NEW.approval_version;
    IF req.org_id<>NEW.org_id OR req.month_start<>NEW.month_start
       OR req.snapshot->>'head' IS DISTINCT FROM encode(NEW.seal_hash,'hex')
       OR req.snapshot->>'seq' IS DISTINCT FROM NEW.seal_seq::text
       OR NOT EXISTS (SELECT FROM document_versions v JOIN documents d ON d.id=v.document_id
          JOIN approval_steps a ON a.version_id=v.id AND a.round=1 AND a.position=1
          JOIN approval_steps b ON b.version_id=v.id AND b.round=1 AND b.position=2
          WHERE v.id=req.version_id AND d.kind='closing' AND v.author_role='TREASURER'
          AND v.created_by=NEW.created_by AND a.kind='President' AND b.kind='VicePresident'
          AND a.decision='Approved' AND b.decision='Approved' AND a.reviewer<>b.reviewer
          AND a.reviewer<>v.created_by AND b.reviewer<>v.created_by)
       OR NOT EXISTS (SELECT FROM bank_results r WHERE r.org_id=req.org_id AND r.term_id=req.term_id
          AND r.month_start=req.month_start AND r.difference=0 AND r.pending=0 AND r.unpaired=0
          AND r.id::text=req.snapshot->'bank'->>'id' AND r.revision::text=req.snapshot->'bank'->>'revision')
       OR EXISTS (SELECT FROM closing_obligations o WHERE o.org_id=req.org_id
          AND o.day>=req.month_start AND o.day<req.month_start+interval '1 month'
          AND (o.kind<>'advance' OR req.advance_reason IS NULL)) THEN
        RAISE EXCEPTION 'unapproved or stale closing' USING ERRCODE='23514',CONSTRAINT='closing_snapshot';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER validate_month_approval BEFORE INSERT ON period_closings
    FOR EACH ROW EXECUTE FUNCTION validate_month_approval();

CREATE FUNCTION require_closing_archive() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF NEW.approval_version IS NOT NULL AND NOT EXISTS
        (SELECT FROM closing_archives WHERE version_id=NEW.approval_version) THEN
        RAISE EXCEPTION 'archive required' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER closing_bundle_required AFTER INSERT ON period_closings
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION require_closing_archive();

CREATE FUNCTION check_receipt_month() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    PERFORM journal_head_locked(NEW.org_id);
    PERFORM require_open_period(NEW.org_id,NEW.spent_on);
    RETURN NEW;
END;
$$;
CREATE TRIGGER receipt_period BEFORE INSERT ON receipts FOR EACH ROW EXECUTE FUNCTION check_receipt_month();

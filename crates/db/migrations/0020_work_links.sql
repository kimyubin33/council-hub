-- An official document can originate in document_versions or record_versions.
-- Validate the exact published version, including its organization and term.
ALTER TABLE assigned_tasks DROP CONSTRAINT assigned_tasks_record_id_fkey;
CREATE FUNCTION verify_task_source() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    IF NEW.record_id IS NOT NULL AND NOT EXISTS(
        SELECT FROM official_records WHERE org_id=NEW.org_id AND term_id=NEW.term_id
        AND id=NEW.record_id AND kind IN ('document','minutes')
    ) THEN
        RAISE EXCEPTION 'Invalid task source' USING ERRCODE='23503';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER valid_task_source BEFORE INSERT OR UPDATE ON assigned_tasks
    FOR EACH ROW EXECUTE FUNCTION verify_task_source();

CREATE TABLE work_notice_reads (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    user_id uuid NOT NULL,
    notice text NOT NULL CHECK(length(notice) BETWEEN 1 AND 100),
    PRIMARY KEY(org_id,term_id,user_id,notice),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY(org_id,user_id) REFERENCES users(org_id,id)
);

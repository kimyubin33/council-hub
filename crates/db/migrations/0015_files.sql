-- Room files keep their original identifiers. Older seed rows have zero versions.
ALTER TABLE files
    ADD COLUMN folder boolean NOT NULL DEFAULT false,
    ADD COLUMN parent_id uuid,
    ADD COLUMN revision bigint NOT NULL DEFAULT 1 CHECK(revision>0),
    ADD COLUMN deleted_at timestamptz,
    ADD COLUMN expires_at timestamptz,
    ADD COLUMN updated_at timestamptz,
    ADD CONSTRAINT file_identity UNIQUE(org_id,term_id,room_id,id),
    ADD CONSTRAINT file_term UNIQUE(org_id,term_id,id),
    ADD CONSTRAINT file_trash CHECK ((deleted_at IS NULL)=(expires_at IS NULL) AND expires_at>=deleted_at),
    ADD CONSTRAINT file_parent FOREIGN KEY(org_id,term_id,room_id,parent_id)
        REFERENCES files(org_id,term_id,room_id,id) ON DELETE RESTRICT;
CREATE UNIQUE INDEX room_file_names ON files(room_id,parent_id,lower(name))
    NULLS NOT DISTINCT WHERE deleted_at IS NULL;
CREATE INDEX expired_files ON files(expires_at) WHERE expires_at IS NOT NULL;

CREATE TABLE file_versions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id)=7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    file_id uuid NOT NULL,
    number integer NOT NULL CHECK(number>0),
    object_id uuid NOT NULL,
    restored_from integer,
    size_bytes bigint NOT NULL CHECK(size_bytes BETWEEN 1 AND 104857600),
    digest bytea NOT NULL CHECK(octet_length(digest)=32),
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(file_id,number),
    UNIQUE(org_id,term_id,file_id,id),
    UNIQUE(file_id,id,digest,size_bytes),
    CHECK((restored_from IS NULL AND object_id=id) OR
          (restored_from IS NOT NULL AND restored_from BETWEEN 1 AND number-1 AND object_id<>id)),
    FOREIGN KEY(file_id,object_id,digest,size_bytes) REFERENCES file_versions(file_id,id,digest,size_bytes),
    FOREIGN KEY(org_id,term_id,file_id) REFERENCES files(org_id,term_id,id) ON DELETE CASCADE,
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX file_usage ON file_versions(org_id) INCLUDE(size_bytes) WHERE object_id=id;
CREATE TABLE file_links (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    file_id uuid NOT NULL,
    version_id uuid NOT NULL,
    document_version uuid NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(version_id,document_version),
    FOREIGN KEY(org_id,term_id,file_id,version_id) REFERENCES file_versions(org_id,term_id,file_id,id) ON DELETE CASCADE,
    FOREIGN KEY(org_id,term_id,document_version) REFERENCES document_versions(org_id,term_id,id),
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX linked_files ON file_links(file_id);
CREATE VIEW evidence_files WITH (security_invoker=true) AS
    SELECT DISTINCT l.file_id FROM file_links l JOIN expense_requests e ON e.version_id=l.document_version;

-- Only cascading removal of expired files can remove their history.
CREATE FUNCTION guard_file_history() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='DELETE' AND NOT EXISTS(SELECT FROM files WHERE id=OLD.file_id) THEN RETURN OLD; END IF;
    RAISE EXCEPTION 'file history is immutable' USING ERRCODE='23514';
END $$;
CREATE TRIGGER guard_file_versions BEFORE UPDATE OR DELETE ON file_versions
    FOR EACH ROW EXECUTE FUNCTION guard_file_history();
CREATE TRIGGER guard_file_links BEFORE UPDATE OR DELETE ON file_links
    FOR EACH ROW EXECUTE FUNCTION guard_file_history();

CREATE FUNCTION guard_room_file() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='DELETE' OR NEW.deleted_at IS NOT NULL THEN
        IF EXISTS(SELECT FROM evidence_files WHERE file_id=OLD.id)
           OR EXISTS(SELECT FROM files WHERE parent_id=OLD.id) THEN
            RAISE EXCEPTION 'linked or nonempty' USING ERRCODE='23514';
        END IF;
    END IF;
    IF TG_OP='DELETE' THEN
        IF OLD.expires_at IS NULL OR OLD.expires_at>clock_timestamp() THEN
            RAISE EXCEPTION 'retention period' USING ERRCODE='23514';
        END IF;
        RETURN OLD;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER guard_room_file BEFORE UPDATE OF deleted_at OR DELETE ON files
    FOR EACH ROW EXECUTE FUNCTION guard_room_file();

-- Queue object deletion in the same commit as metadata removal. Retry outages.
CREATE TABLE file_cleanup (
    object_id uuid PRIMARY KEY,
    org_id uuid NOT NULL REFERENCES orgs(id),
    queued_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

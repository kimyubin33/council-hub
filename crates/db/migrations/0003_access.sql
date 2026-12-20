-- Explicitly revoked memberships never grant access, even to archived terms.
-- Organizational administration is an active mandate, not a historical reader.
CREATE VIEW accessible_memberships WITH (security_invoker = true) AS
    SELECT m.*, (t.closed_at IS NOT NULL OR d.today > t.ends_on) AS archived,
           LEAST(now(), t.closed_at,
               ((t.ends_on + 1)::timestamp AT TIME ZONE 'Asia/Seoul') - interval '1 microsecond') AS access_at
    FROM memberships m
    JOIN terms t ON (t.org_id,t.id)=(m.org_id,m.term_id)
    JOIN users u ON (u.org_id,u.id)=(m.org_id,m.user_id)
    CROSS JOIN (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date AS today) d
    WHERE m.revoked_at IS NULL AND u.disabled_at IS NULL AND t.starts_on<=d.today
      AND (m.role<>'ADMIN' OR (t.closed_at IS NULL AND d.today<=t.ends_on));

ALTER TABLE memberships ADD UNIQUE (org_id,term_id,id);

CREATE TABLE rooms (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    name text NOT NULL CHECK (btrim(name)<>''),
    kind text NOT NULL CHECK (kind IN ('plaza','executive','finance','department','project')),
    department_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    CHECK ((kind='department')=(department_id IS NOT NULL)),
    UNIQUE (org_id,term_id,id),
    UNIQUE (org_id,term_id,department_id),
    FOREIGN KEY (org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY (org_id,term_id,department_id) REFERENCES departments(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE UNIQUE INDEX one_common_room ON rooms(org_id,term_id,kind)
    WHERE kind IN ('plaza','executive','finance');

-- Both pre-existing terms and newly created terms receive the same default rooms.
CREATE FUNCTION provision_common_rooms() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    INSERT INTO rooms(org_id,term_id,kind,name,created_by)
    SELECT NEW.org_id,NEW.id,r.kind,r.name,NEW.created_by FROM
        (VALUES ('plaza','전체 광장'),('executive','임원실'),('finance','회계실')) r(kind,name);
    RETURN NEW;
END;
$$;
CREATE TRIGGER new_term_rooms AFTER INSERT ON terms FOR EACH ROW EXECUTE FUNCTION provision_common_rooms();
INSERT INTO rooms(org_id,term_id,kind,name,created_by)
    SELECT t.org_id,t.id,r.kind,r.name,t.created_by FROM terms t CROSS JOIN
        (VALUES ('plaza','전체 광장'),('executive','임원실'),('finance','회계실')) r(kind,name);

CREATE FUNCTION provision_department_room() RETURNS trigger LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    INSERT INTO rooms(org_id,term_id,kind,department_id,name,created_by)
    VALUES(NEW.org_id,NEW.term_id,'department',NEW.id,NEW.name,NEW.created_by)
    ON CONFLICT (org_id,term_id,department_id) DO UPDATE SET name=excluded.name;
    RETURN NEW;
END;
$$;
CREATE TRIGGER department_room AFTER INSERT OR UPDATE OF name ON departments
    FOR EACH ROW EXECUTE FUNCTION provision_department_room();
INSERT INTO rooms(org_id,term_id,kind,department_id,name,created_by)
    SELECT org_id,term_id,'department',id,name,created_by FROM departments;

-- Only project rooms consult these participation periods. Department access
-- always follows the member's appointed department.
CREATE TABLE room_members (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    room_id uuid NOT NULL,
    membership_id uuid NOT NULL,
    joined_at timestamptz NOT NULL DEFAULT now(),
    left_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    PRIMARY KEY (org_id,term_id,room_id,membership_id,joined_at),
    CHECK (left_at IS NULL OR left_at>=joined_at),
    FOREIGN KEY (org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
    FOREIGN KEY (org_id,term_id,membership_id) REFERENCES memberships(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);

-- Only the publishable fields of a version belong here. Private discussions,
-- attachment URLs, ballots and receipt images never enter this projection.
CREATE TABLE record_versions (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    room_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('document','ledger','minutes','report')),
    status text NOT NULL,
    version integer NOT NULL DEFAULT 1 CHECK (version>0),
    title text NOT NULL CHECK (btrim(title)<>''),
    body text NOT NULL,
    published_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid,
    FOREIGN KEY (org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX publication_timeline ON record_versions(org_id,term_id,published_at DESC,id DESC);
CREATE VIEW official_records WITH (security_invoker = true, security_barrier = true) AS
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
    );

CREATE TABLE messages (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    room_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL,
    UNIQUE (org_id,term_id,id,created_by),
    FOREIGN KEY (org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX room_conversation ON messages(org_id,term_id,room_id,created_at DESC,id DESC);

CREATE TABLE message_versions (
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    message_id uuid NOT NULL,
    version integer NOT NULL CHECK (version>0),
    body text NOT NULL CHECK (btrim(body)<>'' AND length(body)<=4000),
    request_key text NOT NULL CHECK (length(request_key) BETWEEN 1 AND 128),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL,
    PRIMARY KEY(message_id,version),
    UNIQUE(org_id,term_id,created_by,request_key),
    FOREIGN KEY (org_id,term_id,message_id,created_by)
        REFERENCES messages(org_id,term_id,id,created_by)
);

-- This stage exposes ordinary file metadata only. Storage and versions follow in 4-1.
CREATE TABLE files (
    id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    room_id uuid NOT NULL,
    name text NOT NULL CHECK (btrim(name)<>''),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL,
    FOREIGN KEY (org_id,term_id,room_id) REFERENCES rooms(org_id,term_id,id),
    FOREIGN KEY (org_id,created_by) REFERENCES users(org_id,id)
);
CREATE INDEX room_files ON files(org_id,term_id,room_id,created_at DESC,id DESC);

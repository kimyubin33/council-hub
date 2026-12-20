-- Account policy is shared by all terms of one organisation. An immutable
-- proposal belongs to the term and published version that authorised it.
ALTER TABLE documents DROP CONSTRAINT documents_kind_check,
    DROP CONSTRAINT documents_matter_check,
    ADD CHECK (kind IN ('plan','letter','other','settings')),
    ADD CHECK (matter IN ('Ordinary','RoleChange','ApprovalRuleChange','RegulationAmendment','SettingsChange')),
    ADD CHECK ((kind='settings')=(matter='SettingsChange'));
ALTER TABLE document_versions DROP CONSTRAINT document_versions_author_role_check,
    ADD CHECK (author_role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER','DEPT_LEAD','ADMIN'));

-- The same catalogue supplies UI bounds, validation and defaults at login.
CREATE VIEW setting_definitions (key,label,unit,default_value,minimum,maximum) AS VALUES
    ('session_days','세션 무활동 만료','일',30,1,365),
    ('login_attempts','로그인 실패 한도','회',5,1,20),
    ('lock_minutes','로그인 잠금 시간','분',15,1,1440);
ALTER TABLE users DROP CONSTRAINT users_failed_attempts_check,
    ADD CHECK (failed_attempts BETWEEN 0 AND 19);

CREATE TABLE setting_proposals (
    version_id uuid PRIMARY KEY,
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    key text NOT NULL CHECK (key IN ('session_days','login_attempts','lock_minutes')),
    revision integer NOT NULL CHECK (revision >= 0),
    previous integer NOT NULL,
    proposed integer NOT NULL CHECK (proposed <> previous),
    reason text NOT NULL CHECK (length(btrim(reason)) BETWEEN 1 AND 500),
    FOREIGN KEY (org_id,term_id,version_id) REFERENCES document_versions(org_id,term_id,id),
    UNIQUE (org_id,key,version_id)
);
CREATE TABLE setting_applications (
    org_id uuid NOT NULL,
    key text NOT NULL,
    revision integer NOT NULL CHECK (revision>0),
    version_id uuid NOT NULL UNIQUE,
    applied_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (org_id,key,revision),
    FOREIGN KEY (org_id,key,version_id) REFERENCES setting_proposals(org_id,key,version_id)
);
CREATE TRIGGER retain_setting_proposals BEFORE UPDATE OR DELETE OR TRUNCATE ON setting_proposals
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();
CREATE TRIGGER retain_setting_applications BEFORE UPDATE OR DELETE OR TRUNCATE ON setting_applications
    FOR EACH STATEMENT EXECUTE FUNCTION protect_submission();

CREATE FUNCTION council_setting(tenant uuid, field text) RETURNS integer
LANGUAGE sql STABLE AS $$
    SELECT coalesce((
        SELECT p.proposed FROM setting_applications a
        JOIN setting_proposals p ON p.version_id=a.version_id
        WHERE a.org_id=tenant AND a.key=field ORDER BY a.revision DESC LIMIT 1
    ), d.default_value) FROM setting_definitions d WHERE d.key=field
$$;

CREATE FUNCTION verify_setting_application() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM setting_proposals p
        JOIN setting_definitions f ON f.key=p.key
        JOIN document_versions v ON v.id=p.version_id
        JOIN documents d ON d.id=v.document_id
        JOIN current_memberships admin ON (admin.org_id,admin.term_id,admin.user_id)=(v.org_id,v.term_id,v.created_by)
        WHERE (p.org_id,p.key,p.version_id)=(NEW.org_id,NEW.key,NEW.version_id)
          AND d.matter='SettingsChange' AND v.author_role='ADMIN' AND admin.role='ADMIN'
          AND p.proposed BETWEEN f.minimum AND f.maximum
          AND p.revision+1=NEW.revision AND p.previous=council_setting(p.org_id,p.key)
          AND p.revision=coalesce((SELECT max(a.revision) FROM setting_applications a
                                   WHERE a.org_id=p.org_id AND a.key=p.key),0)
          AND (SELECT count(*) FROM approval_steps s JOIN current_memberships m
                ON (m.org_id,m.term_id,m.user_id)=(s.org_id,s.term_id,s.reviewer)
                WHERE s.version_id=v.id AND s.round=1 AND s.decision='Approved'
                  AND s.delegation_id IS NULL AND s.reviewer<>v.created_by
                  AND ((s.kind='President' AND m.role='PRESIDENT') OR
                       (s.kind='VicePresident' AND m.role='VICE_PRESIDENT'))
                  AND NOT EXISTS (SELECT FROM document_conflicts c
                                  WHERE c.document_id=d.id AND c.user_id=s.reviewer))=2
    ) THEN
        RAISE EXCEPTION 'invalid settings approval' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER require_setting_approval BEFORE INSERT ON setting_applications
    FOR EACH ROW EXECUTE FUNCTION verify_setting_application();

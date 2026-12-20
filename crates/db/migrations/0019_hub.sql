-- Keep the signed minutes immutable. Both new and historical assignments
-- use the original meeting task id, even after completion or reopening.
CREATE TABLE assigned_tasks (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    created_by uuid NOT NULL,
    owner_id uuid NOT NULL,
    backup_id uuid CHECK(backup_id<>owner_id),
    weight smallint NOT NULL CHECK(weight IN (1,2,3,5)),
    title text NOT NULL CHECK(length(btrim(title)) BETWEEN 1 AND 160),
    due_on date NOT NULL,
    record_id uuid REFERENCES record_versions(id),
    FOREIGN KEY(org_id,term_id) REFERENCES terms(org_id,id),
    FOREIGN KEY(org_id,created_by) REFERENCES users(org_id,id),
    FOREIGN KEY(org_id,owner_id) REFERENCES users(org_id,id),
    FOREIGN KEY(org_id,backup_id) REFERENCES users(org_id,id)
);
CREATE INDEX assigned_tasks_owner ON assigned_tasks(org_id,term_id,owner_id,due_on);
CREATE TABLE task_progress (
    id uuid PRIMARY KEY,
    assigned_id uuid REFERENCES assigned_tasks(id),
    meeting_task_id uuid REFERENCES meeting_tasks(id),
    revision integer NOT NULL CHECK(revision>1),
    completed_at timestamptz,
    CHECK(num_nonnulls(assigned_id,meeting_task_id)=1 AND id=coalesce(assigned_id,meeting_task_id))
);
CREATE VIEW work_items WITH (security_invoker=true) AS
    SELECT t.*,coalesce(p.revision,1) AS revision,p.completed_at
    FROM (
        SELECT id,org_id,term_id,owner_id,backup_id,weight,title,due_on,record_id,false AS minutes FROM assigned_tasks
        UNION ALL
        SELECT t.id,m.org_id,m.term_id,t.owner_id,NULL,NULL,t.title,t.due_on,t.record_id,true
        FROM meeting_tasks t JOIN meetings m ON m.id=t.meeting_id AND m.record_id=t.record_id
        WHERE m.phase='done'
    ) t LEFT JOIN task_progress p USING(id);
CREATE TABLE user_preferences (
    user_id uuid PRIMARY KEY REFERENCES users(id),
    settings jsonb NOT NULL CHECK(jsonb_typeof(settings)='object')
);
CREATE TABLE pending_totp (
    session_id uuid PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
    secret bytea NOT NULL CHECK(octet_length(secret)=48),
    expires_at timestamptz NOT NULL
);

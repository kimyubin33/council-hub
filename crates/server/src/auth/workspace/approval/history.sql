-- Ordered domain snapshots from immutable versions and their signed rounds.
SELECT d.id,d.created_by,u.name AS author_name,dept.name AS department,d.kind,d.matter,d.revision,
    CASE WHEN d.kind='expense' THEN (
        SELECT x.amount FROM document_versions v JOIN expense_requests x ON x.version_id=v.id
        WHERE v.document_id=d.id ORDER BY v.number DESC LIMIT 1
    ) END AS expense_amount,
    CASE WHEN $3::uuid IS NULL THEN d.draft - 'body' ELSE d.draft END AS draft,
    EXISTS(SELECT FROM document_conflicts c WHERE c.document_id=d.id AND c.user_id=$4) AS conflict,
    CASE WHEN $4::uuid IS NULL THEN ARRAY(SELECT user_id FROM document_conflicts c
        WHERE c.document_id=d.id) END AS conflicts,
    COALESCE(history.versions,'[]'::jsonb) AS versions
FROM documents d
JOIN users u ON (u.org_id,u.id)=(d.org_id,d.created_by)
LEFT JOIN LATERAL (
    SELECT jsonb_agg(jsonb_build_object(
        'number',v.number,'author_role',v.author_role,
        'content',jsonb_build_object('department_id',v.department_id,'title',v.title,
            'body',CASE WHEN $3::uuid IS NULL THEN '' ELSE v.body END),
        'previous_reviews',rounds.items - (-1),'review',rounds.items->-1
    ) ORDER BY v.number) AS versions
    FROM document_versions v
    CROSS JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object(
            'target',jsonb_build_object('version',r.version_id,'round',r.round),
            'department_id',r.department_id,'corrected_by',r.corrected_by,
            'requested_at',r.requested_at,'steps',steps.items
        ) ORDER BY r.round) AS items
        FROM approval_rounds r
        CROSS JOIN LATERAL (
            SELECT jsonb_agg(jsonb_build_object(
                'kind',s.kind,'decision',s.decision,'reviewer',s.reviewer,
                'reason',CASE WHEN $3::uuid IS NOT NULL THEN s.reason END,
                'decided_at',floor(extract(epoch FROM s.decided_at))::bigint,
                'delegation',CASE WHEN g.id IS NOT NULL THEN
                    jsonb_build_object('id',g.id,'absent',g.absent) END
            ) ORDER BY s.position) AS items
            FROM approval_steps s LEFT JOIN delegations g ON g.id=s.delegation_id
            WHERE s.version_id=r.version_id AND s.round=r.round
        ) steps
        WHERE r.version_id=v.id
    ) rounds
    WHERE v.document_id=d.id
) history ON true
LEFT JOIN departments dept ON dept.org_id=d.org_id AND dept.term_id=d.term_id
    AND dept.id=(CASE WHEN d.draft IS NOT NULL THEN d.draft->>'department_id'
        ELSE history.versions->-1->'review'->>'department_id' END)::uuid
WHERE d.org_id=$1 AND d.term_id=$2 AND ($3::uuid IS NULL OR d.id=$3)
    AND (d.created_by=$4 OR d.draft IS NULL OR $3 IS NOT NULL)
    -- A system sweep needs only the latest unfinished round, never drafts.
    AND ($4::uuid IS NOT NULL OR (d.draft IS NULL AND EXISTS (
        SELECT FROM document_versions v JOIN approval_steps s ON s.version_id=v.id
        WHERE v.document_id=d.id
          AND v.number=(SELECT max(number) FROM document_versions WHERE document_id=d.id)
          AND s.round=(SELECT max(round) FROM approval_rounds WHERE version_id=v.id)
        HAVING bool_or(s.decision='Pending') AND NOT bool_or(s.decision='Rejected')
    )))
ORDER BY d.id DESC

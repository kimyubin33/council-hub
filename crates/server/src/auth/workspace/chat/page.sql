-- Filter in the authorized room before limiting. Return only the most recent
-- version, including placeholders for removed parents. No history leaks into search.
WITH page AS MATERIALIZED (
    SELECT m.*,v.body,v.version,v.deleted
    FROM messages m JOIN rooms r ON r.id=m.room_id
    JOIN LATERAL (SELECT body,version,deleted FROM message_versions WHERE message_id=m.id
                  ORDER BY version DESC LIMIT 1) v ON true
    WHERE m.room_id=$1 AND ($3::bigint IS NULL OR m.seq<$3)
      AND ($4::text IS NULL OR (NOT v.deleted AND strpos(lower(v.body),lower($4))>0))
      AND ($5::uuid IS NULL OR m.id=$5 OR m.reply_to=$5)
      AND ($6::uuid IS NULL OR r.department_id=$6)
    ORDER BY m.seq DESC LIMIT 51
)
SELECT jsonb_build_object(
    'id',p.id,'seq',p.seq,'room_id',p.room_id,'body',p.body,'version',p.version,
    'meeting_id',p.meeting_id,'agenda_number',p.agenda_number,'event',p.meeting_event,'vote_id',p.vote_id,
    'locked',EXISTS(SELECT FROM meetings mt WHERE mt.id=p.meeting_id AND mt.phase<>'live')
          OR EXISTS(SELECT FROM rule_notices WHERE message_id=p.id),
    'deleted',p.deleted,'created_by',p.created_by,'author',u.name,'role',author.role,
    'at',floor(extract(epoch FROM p.created_at))::bigint,
    'reply_to',p.reply_to,'parent',left(parent.body,80),
    'replies',(SELECT count(*) FROM messages WHERE reply_to=p.id),
    'readers',(SELECT count(*) FROM room_reads WHERE room_id=p.room_id
               AND user_id<>p.created_by AND through_seq>=p.seq),
    'likes',(SELECT count(*) FROM message_likes WHERE message_id=p.id),
    'liked',EXISTS(SELECT FROM message_likes WHERE message_id=p.id AND user_id=$2),
    'mentions',CASE WHEN NOT p.deleted THEN ARRAY(
        SELECT name FROM users WHERE id=ANY(p.mentions) ORDER BY name) ELSE '{}'::text[] END,
    'mentioned',NOT p.deleted AND $2=ANY(p.mentions),
    'file',CASE WHEN NOT p.deleted AND f.id IS NOT NULL THEN jsonb_build_object(
        'id',fv.id,'file_id',f.id,'name',f.name,'number',fv.number) END,
    'document',CASE WHEN NOT p.deleted AND dv.id IS NOT NULL THEN jsonb_build_object(
        'id',dv.id,'title',dv.title,'number',dv.number,'kind',d.kind) END)
FROM page p JOIN users u ON u.id=p.created_by
LEFT JOIN LATERAL (SELECT role FROM memberships WHERE term_id=p.term_id AND user_id=p.created_by
    ORDER BY revoked_at DESC NULLS FIRST LIMIT 1) author ON true
LEFT JOIN LATERAL (SELECT body FROM message_versions WHERE message_id=p.reply_to
    ORDER BY version DESC LIMIT 1) parent ON true
LEFT JOIN file_versions fv ON fv.id=p.file_version
LEFT JOIN files f ON f.id=fv.file_id AND f.room_id=p.room_id AND f.deleted_at IS NULL
LEFT JOIN document_versions dv ON dv.id=p.document_version
LEFT JOIN documents d ON d.id=dv.document_id
ORDER BY p.seq DESC

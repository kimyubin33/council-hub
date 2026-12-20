-- Sequence assignment is serialized per room by the message writer. Backfill
-- existing conversations in timestamp order, including equal seed timestamps.
ALTER TABLE messages ADD COLUMN seq bigint;
WITH ranked AS (
    SELECT id,row_number() OVER (ORDER BY created_at,id) AS n FROM messages
)
UPDATE messages m SET seq=r.n FROM ranked r WHERE r.id=m.id;
ALTER TABLE messages ALTER COLUMN seq SET NOT NULL,
    ALTER COLUMN seq ADD GENERATED ALWAYS AS IDENTITY,
    ADD UNIQUE (room_id,seq),
    ADD UNIQUE (room_id,id),
    ADD COLUMN reply_to uuid,
    ADD COLUMN mentions uuid[] NOT NULL DEFAULT '{}',
    ADD COLUMN file_version uuid REFERENCES file_versions(id) ON DELETE SET NULL,
    ADD COLUMN document_version uuid,
    ADD FOREIGN KEY (room_id,reply_to) REFERENCES messages(room_id,id),
    ADD FOREIGN KEY (org_id,term_id,document_version) REFERENCES document_versions(org_id,term_id,id);
SELECT setval(pg_get_serial_sequence('messages','seq'),coalesce(max(seq),0)+1,false) FROM messages;
CREATE INDEX thread_page ON messages(reply_to,seq);
CREATE INDEX chat_attachment ON messages(file_version) WHERE file_version IS NOT NULL;

-- Retain the user's original request even after a file expires. A tombstone
-- replaces the visible text, never the immutable earlier versions.
ALTER TABLE message_versions
    ADD COLUMN deleted boolean NOT NULL DEFAULT false,
    ADD COLUMN context jsonb NOT NULL DEFAULT '{}';

CREATE TABLE room_reads (
    room_id uuid NOT NULL REFERENCES rooms(id),
    user_id uuid NOT NULL REFERENCES users(id),
    through_seq bigint NOT NULL,
    PRIMARY KEY(room_id,user_id),
    FOREIGN KEY(room_id,through_seq) REFERENCES messages(room_id,seq)
);
CREATE TABLE message_likes (
    message_id uuid NOT NULL REFERENCES messages(id),
    user_id uuid NOT NULL REFERENCES users(id),
    PRIMARY KEY(message_id,user_id)
);
-- An independent transaction marker also works with multiple server processes.
CREATE TABLE chat_changes (
    room_id uuid PRIMARY KEY REFERENCES rooms(id),
    revision bigint NOT NULL DEFAULT 1
);

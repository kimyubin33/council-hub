-- Each row is an eligible (recipient, version, round). The two writes have
-- disjoint keys. Closed requests remain in history without counting as unread.
WITH eligible AS (
    SELECT * FROM jsonb_to_recordset($3) AS p(recipient uuid, version_id uuid, round integer, due boolean)
), resolved AS (
    UPDATE notifications n SET resolved_at=clock_timestamp(), changed_id=uuidv7()
    WHERE org_id=$1 AND term_id=$2 AND kind IN ('requested','reminder') AND resolved_at IS NULL
      AND NOT EXISTS (SELECT FROM eligible e WHERE (e.recipient,e.version_id,e.round) =
          (n.recipient,n.version_id,n.round))
)
INSERT INTO notifications(org_id,term_id,recipient,version_id,round,kind)
SELECT $1,$2,e.recipient,e.version_id,e.round,k.kind
FROM eligible e CROSS JOIN (VALUES ('requested'),('reminder')) AS k(kind)
WHERE (k.kind='requested' OR e.due)
  AND NOT EXISTS (SELECT FROM notifications n
      WHERE (n.version_id,n.round,n.recipient,n.kind)=(e.version_id,e.round,e.recipient,k.kind)
        AND n.resolved_at IS NULL)
ORDER BY e.version_id,e.round,e.recipient,k.kind DESC
ON CONFLICT(version_id,round,recipient,kind) DO UPDATE SET
    resolved_at=NULL, read_at=NULL, changed_id=uuidv7()
WHERE notifications.resolved_at IS NOT NULL;

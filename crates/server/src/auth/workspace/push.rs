//! Collect the same unread events as the app, without touching session expiry.
//! The provider receives only a rotating, opaque installation binding.
use super::*;
use sqlx::PgPool;
use std::{collections::BTreeSet, time::Duration};
use time::OffsetDateTime;
mod fcm;
pub use fcm::Fcm;

#[derive(Clone, Copy)]
pub struct Enabled;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    token: String,
}

pub(super) async fn register(mut a: Actor, req: Request) -> AuthResult {
    if a.member.archived || matches!(a.member.role, Role::Admin | Role::Auditor) {
        return Err(DENIED);
    }
    if req.extensions().get::<Enabled>().is_none() {
        return Ok(Json(json!({"enabled":false})));
    }
    let registration: Registration =
        serde_json::from_value(calendar::body(req).await?).map_err(|_| INVALID)?;
    let token = registration.token;
    if !(20..=4096).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(INVALID);
    }
    sqlx::query("DELETE FROM push_devices WHERE token=$1 AND session_id<>$2")
        .bind(&token)
        .bind(a.session_id)
        .execute(&mut *a.tx)
        .await?;
    let binding:Uuid=sqlx::query_scalar("INSERT INTO push_devices AS d (session_id,term_id,token) VALUES ($1,$2,$3)
        ON CONFLICT(session_id) DO UPDATE SET term_id=excluded.term_id,token=excluded.token,
        binding=CASE WHEN (d.token,d.term_id)=(excluded.token,excluded.term_id) THEN d.binding ELSE excluded.binding END,
        delivered=CASE WHEN d.term_id=excluded.term_id THEN d.delivered ELSE '{}' END
        RETURNING binding")
        .bind(a.session_id).bind(a.term()).bind(&token).fetch_one(&mut *a.tx).await?;
    a.tx.commit().await?;
    Ok(Json(json!({"enabled":true,"binding":binding})))
}

pub enum Delivery {
    Sent,
    Unregistered,
    Retry,
}
#[async_trait::async_trait]
pub trait Gateway: Send + Sync {
    async fn send(&self, token: &str, binding: Uuid) -> Delivery;
}

fn quiet(p: &Value, minute: i64) -> bool {
    let (Some(start), Some(end)) = (p["quiet"][0].as_i64(), p["quiet"][1].as_i64()) else {
        return false;
    };
    if start <= end {
        (start..end).contains(&minute)
    } else {
        minute >= start || minute < end
    }
}
fn enabled(p: &Value, kind: &str) -> bool {
    matches!(kind, "requested" | "delegation")
        || !p["mobile"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == kind))
}

async fn unread(a: &mut Actor, p: &Value, now: i64) -> AuthResult<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    let notices: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id,kind FROM notifications WHERE org_id=$1 AND term_id=$2 AND recipient=$3
        AND read_at IS NULL AND resolved_at IS NULL",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(a.user())
    .fetch_all(&mut *a.tx)
    .await?;
    for (id, kind) in notices {
        let k = match kind.as_str() {
            "requested" | "reminder" => "requested",
            "approved" | "rejected" => "result",
            "archive" => "closing",
            _ => continue,
        };
        if enabled(p, k) {
            keys.insert(format!("approval-{id}"));
        }
    }
    for n in hub::notices(a).await? {
        if let (Some(key), Some(kind)) = (n["key"].as_str(), n["kind"].as_str())
            && n["read"] == false
            && enabled(p, kind)
        {
            keys.insert(format!("work-{key}"));
        }
    }
    if enabled(p, "mention") {
        let ids:Vec<Uuid>=sqlx::query_scalar("SELECT m.id FROM messages m LEFT JOIN room_reads r ON r.room_id=m.room_id AND r.user_id=$2
            JOIN LATERAL (SELECT deleted FROM message_versions WHERE message_id=m.id ORDER BY version DESC LIMIT 1) v ON true
            WHERE m.room_id=ANY($1) AND m.created_by<>$2 AND $2=ANY(m.mentions)
            AND m.seq>coalesce(r.through_seq,0) AND NOT v.deleted")
            .bind(a.rooms()).bind(a.user()).fetch_all(&mut *a.tx).await?;
        keys.extend(ids.into_iter().map(|id| format!("mention-{id}")));
    }
    if enabled(p, "deadline") {
        for e in calendar::due(a, now).await? {
            keys.insert(format!(
                "event-{}-{}-{}",
                e["id"], e["revision"], e["start"]
            ));
        }
    }
    Ok(keys)
}

async fn deliver(db: &PgPool, gateway: &dyn Gateway, id: Uuid, term: Uuid) -> AuthResult<()> {
    let session=sqlx::query_as::<_,Session>("SELECT s.id,s.user_id,s.org_id FROM sessions s
        JOIN users u ON (u.id,u.org_id)=(s.user_id,s.org_id)
        JOIN current_memberships m ON (m.user_id,m.org_id)=(s.user_id,s.org_id)
        WHERE s.id=$1 AND m.term_id=$2 AND m.role NOT IN ('ADMIN','AUDITOR')
        AND s.revoked_at IS NULL AND s.last_used_at>clock_timestamp()-make_interval(days=>council_setting(s.org_id,'session_days'))
        AND (s.totp_verified OR (u.totp_secret IS NULL AND NOT EXISTS(
            SELECT FROM accessible_memberships a WHERE a.org_id=s.org_id AND a.user_id=s.user_id
            AND a.role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER'))))")
        .bind(id).bind(term).fetch_optional(db).await?;
    let Some(session) = session else {
        sqlx::query("DELETE FROM push_devices WHERE session_id=$1 AND term_id=$2")
            .bind(id)
            .bind(term)
            .execute(db)
            .await?;
        return Ok(());
    };
    let filters = Filters {
        term_id: Some(term.try_into().map_err(|_| INTERNAL)?),
        ..Default::default()
    };
    let mut a = Actor::authorize(db, session, filters, Target::default()).await?;
    if a.member.archived {
        return Ok(());
    }
    let device:Option<(Uuid,String,Vec<String>)>=sqlx::query_as("SELECT binding,token,delivered FROM push_devices
        WHERE session_id=$1 AND term_id=$2 AND next_attempt<=clock_timestamp() FOR UPDATE SKIP LOCKED")
        .bind(id).bind(term).fetch_optional(&mut *a.tx).await?;
    let Some((binding, token, previous)) = device else {
        return Ok(());
    };
    let prefs = hub::prefs(&mut a).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    if quiet(&prefs, (now + 32400).rem_euclid(86400) / 60) {
        return Ok(());
    }
    let keys = unread(&mut a, &prefs, now).await?;
    let delivered: BTreeSet<_> = previous.into_iter().collect();
    if keys.is_subset(&delivered) {
        return Ok(());
    }
    // A committed lease keeps concurrent workers from sending twice. Do not
    // hold a connection or block sign-out during the network round trip.
    sqlx::query("UPDATE push_devices SET next_attempt=clock_timestamp()+interval '2 minutes' WHERE binding=$1")
        .bind(binding).execute(&mut *a.tx).await?;
    a.tx.commit().await?;
    match tokio::time::timeout(Duration::from_secs(20), gateway.send(&token, binding)).await {
        Ok(Delivery::Sent) => {
            sqlx::query("UPDATE push_devices SET delivered=$2,next_attempt=clock_timestamp() WHERE binding=$1")
                .bind(binding).bind(keys.into_iter().collect::<Vec<_>>()).execute(db).await?;
        }
        Ok(Delivery::Unregistered) => {
            sqlx::query("DELETE FROM push_devices WHERE binding=$1")
                .bind(binding)
                .execute(db)
                .await?;
        }
        _ => tracing::warn!("push_retry_pending"),
    }
    Ok(())
}

pub async fn sweep(db: &PgPool, gateway: &dyn Gateway) -> Result<(), HttpError> {
    use futures_util::{StreamExt, stream};
    let devices:Vec<(Uuid,Uuid)>=sqlx::query_as("SELECT session_id,term_id FROM push_devices WHERE next_attempt<=clock_timestamp() ORDER BY next_attempt")
        .fetch_all(db).await?;
    let mut jobs = stream::iter(devices)
        .map(|(id, term)| deliver(db, gateway, id, term))
        .buffer_unordered(3);
    let mut result = Ok(());
    while let Some(job) = jobs.next().await {
        if let Err(e) = job {
            result = Err(e)
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mandatory_notices_wait_for_quiet_hours_and_skip_mutes() {
        let p = json!({"mobile":["requested","delegation","mention"],"app":["deadline"],"quiet":[1320,480]});
        assert!(enabled(&p, "requested") && enabled(&p, "delegation") && enabled(&p, "deadline"));
        assert!(!enabled(&p, "mention"));
        assert!(quiet(&p, 1320) && quiet(&p, 0) && quiet(&p, 479));
        assert!(!quiet(&p, 480) && !quiet(&p, 1319));
        assert!(quiet(&json!({"quiet":[720,840]}), 720));
        assert!(!quiet(&Value::Null, 0));
    }
}

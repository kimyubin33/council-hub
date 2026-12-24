//! First activation of a term. No enrollment token can authorize workspace APIs.
mod issue;
pub(super) use issue::check_invite;
pub use issue::{issue_officer, officer_trial};

use super::{
    Auth, AuthResult, CONFLICT, DENIED, FAILED, INVALID, Input, audit, crypto, nonempty, sessions,
    workspace,
};
use axum::{Extension, Json, extract::ConnectInfo};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use std::net::SocketAddr;
use uuid::Uuid;

#[derive(FromRow)]
struct Ticket {
    id: Uuid,
    org_id: Uuid,
    term_id: Uuid,
    account_id: Uuid,
    role: String,
    email: String,
    name: String,
    existing_account: bool,
    token_subject: String,
    device_name: String,
    consumed: bool,
    pending_secret: Option<Vec<u8>>,
    term_name: String,
    expires_in: i32,
}
#[derive(FromRow, Default)]
struct Account {
    password_hash: Option<String>,
    totp_secret: Option<Vec<u8>>,
    last_totp_step: Option<i64>,
    linked: bool,
}

impl Ticket {
    async fn lock(db: &mut PgConnection, token: &str) -> AuthResult<Self> {
        sqlx::query_as(
          "SELECT e.id,e.org_id,e.term_id,e.account_id,e.role,e.email,e.name,e.existing_account,
           e.token_subject,e.device_name,e.consumed_at IS NOT NULL AS consumed,e.pending_secret,t.name AS term_name,
           greatest(1,floor(extract(epoch FROM (least(e.token_until,(t.ends_on+1)::timestamp AT TIME ZONE 'Asia/Seoul')
           -clock_timestamp()))))::integer AS expires_in
           FROM officer_enrollments e JOIN terms t ON (t.org_id,t.id)=(e.org_id,e.term_id)
           WHERE e.enrollment_hash=$1 AND e.token_until>clock_timestamp() AND e.revoked_at IS NULL
           AND e.activated_at IS NULL AND t.closed_at IS NULL
           AND (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on
           AND ((e.consumed_at IS NULL AND e.expires_at>clock_timestamp()) OR
                (e.bound_subject=e.token_subject AND e.pending_until>clock_timestamp()))
           FOR UPDATE OF e FOR SHARE OF t")
           .bind(crypto::fingerprint(token)).fetch_optional(db).await?.ok_or(FAILED)
    }

    async fn account(&self, db: &mut PgConnection) -> AuthResult<Account> {
        let collision: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM google_identities WHERE org_id=$1
             AND subject=$2 AND user_id<>$3)
             OR EXISTS(SELECT FROM memberships WHERE org_id=$1 AND term_id=$4 AND
             (user_id=$3 OR role=$5) AND (user_id<>$3 OR role<>$5 OR revoked_at IS NOT NULL))",
        )
        .bind(self.org_id)
        .bind(&self.token_subject)
        .bind(self.account_id)
        .bind(self.term_id)
        .bind(&self.role)
        .fetch_one(&mut *db)
        .await?;
        if collision {
            return Err(DENIED);
        }
        if !self.existing_account {
            return Ok(Account::default());
        }
        sqlx::query_as("SELECT u.password_hash,u.totp_secret,u.last_totp_step,g.subject IS NOT NULL AS linked
             FROM users u LEFT JOIN google_identities g ON (u.org_id,u.id)=(g.org_id,g.user_id)
             WHERE u.org_id=$1 AND u.id=$2 AND lower(u.email)=$3 AND u.disabled_at IS NULL
             AND (g.subject=$4 OR (g.subject IS NULL AND u.password_hash IS NOT NULL))
             AND (u.locked_until IS NULL OR u.locked_until<=clock_timestamp()) FOR NO KEY UPDATE OF u")
             .bind(self.org_id).bind(self.account_id).bind(&self.email).bind(&self.token_subject)
             .fetch_optional(db).await?.ok_or(DENIED)
    }
}

pub(super) async fn begin(
    auth: &Auth,
    org: Uuid,
    sub: &str,
    email: &str,
    hosted: bool,
    device: &str,
) -> AuthResult<Option<Json<Value>>> {
    let mut tx = auth.pool.begin().await?;
    let candidates:Vec<(Uuid,Option<String>,Option<String>)>=sqlx::query_as(
        "SELECT e.id,e.expected_subject,e.bound_subject FROM officer_enrollments e
        JOIN terms t ON (t.org_id,t.id)=(e.org_id,e.term_id)
        WHERE e.org_id=$1 AND e.email=lower($2) AND e.revoked_at IS NULL AND e.activated_at IS NULL
        AND t.closed_at IS NULL AND (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on
        ORDER BY e.id FOR UPDATE OF e")
        .bind(org).bind(email).fetch_all(&mut *tx).await?;
    if candidates.is_empty() {
        return Ok(None);
    }
    let [(id, expected, bound)] = candidates.as_slice() else {
        return Err(CONFLICT);
    };
    if (!hosted && expected.is_none())
        || expected.as_deref().is_some_and(|s| s != sub)
        || bound.as_deref().is_some_and(|s| s != sub)
    {
        return Err(FAILED);
    }
    let token = crypto::token()?;
    sqlx::query("UPDATE officer_enrollments SET enrollment_hash=$2,token_subject=$3,device_name=$4,
        token_until=LEAST(clock_timestamp()+interval '10 minutes',coalesce(pending_until,expires_at))
        WHERE id=$1")
        .bind(id).bind(crypto::fingerprint(&token)).bind(sub).bind(device).execute(&mut *tx).await?;
    let t = Ticket::lock(&mut tx, &token).await?;
    let account = t.account(&mut tx).await?;
    tx.commit().await?;
    Ok(Some(Json(
        json!({"enrollment":token,"officer":true,"term":t.term_name,"role":t.role,
        "expires_in":t.expires_in,"code_required":!t.consumed,"password_required":!t.consumed && t.existing_account && !account.linked}),
    )))
}

type Peer = Option<Extension<ConnectInfo<SocketAddr>>>;

async fn buckets(db: &mut PgConnection, t: &Ticket, peer: Peer) -> AuthResult<Vec<Vec<u8>>> {
    let source = peer
        .map(|Extension(ConnectInfo(s))| s.ip().to_string())
        .unwrap_or_default();
    let buckets = vec![
        crypto::fingerprint(&format!("account/{}/{}", t.org_id, t.email)),
        crypto::fingerprint(&format!("source/{source}")),
    ];
    sqlx::query("DELETE FROM officer_attempts WHERE until_at<=clock_timestamp()")
        .execute(&mut *db)
        .await?;
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM officer_attempts WHERE bucket=ANY($1)
        AND failures>=5 AND until_at>clock_timestamp())",
    )
    .bind(&buckets)
    .fetch_one(db)
    .await?;
    if blocked {
        return Err(DENIED);
    }
    Ok(buckets)
}

async fn fail(mut tx: Transaction<'_, Postgres>, t: &Ticket, buckets: Vec<Vec<u8>>) -> AuthResult {
    for bucket in buckets {
        sqlx::query(
            "INSERT INTO officer_attempts VALUES($1,1,clock_timestamp()+interval '15 minutes')
            ON CONFLICT(bucket) DO UPDATE SET failures=LEAST(5,officer_attempts.failures+1),
            until_at=excluded.until_at",
        )
        .bind(bucket)
        .execute(&mut *tx)
        .await?;
    }
    audit(
        &mut tx,
        t.org_id,
        None,
        "OFFICER_FAILED",
        "officer_enrollment",
        t.id,
    )
    .await?;
    tx.commit().await?;
    Err(FAILED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Code {
    enrollment: String,
    code: String,
    password: Option<String>,
    consent: bool,
}

pub(super) async fn consume(
    auth: Auth,
    provider: Option<Extension<super::Google>>,
    peer: Peer,
    Input(input): Input<Code>,
) -> AuthResult {
    let Extension(_) = provider.ok_or(super::UNAVAILABLE)?;
    if !input.consent {
        return Err(INVALID);
    }
    let mut tx = auth.pool.begin().await?;
    let t = Ticket::lock(&mut tx, &input.enrollment).await?;
    if t.consumed {
        return Err(FAILED);
    }
    let limits = buckets(&mut tx, &t, peer).await?;
    let account = t.account(&mut tx).await?;
    let code = input
        .code
        .trim()
        .replace(['-', ' '], "")
        .to_ascii_uppercase();
    let valid = if t.existing_account && !account.linked {
        match input.password {
            Some(p) if !p.is_empty() && p.len() <= 1024 => {
                crypto::matches_password(p, account.password_hash).await?
            }
            _ => false,
        }
    } else {
        input.password.is_none()
    };
    if !valid || code.len() != 16 {
        return fail(tx, &t, limits).await;
    }
    let token = crypto::token()?;
    let changed = sqlx::query(
        "UPDATE officer_enrollments SET code_hash=NULL,consumed_at=clock_timestamp(),
        bound_subject=token_subject,pending_until=clock_timestamp()+interval '10 minutes',
        enrollment_hash=$3,token_until=clock_timestamp()+interval '10 minutes'
        WHERE id=$1 AND code_hash=$2 AND expires_at>clock_timestamp() AND consumed_at IS NULL
          AND token_until>clock_timestamp() AND revoked_at IS NULL",
    )
    .bind(t.id)
    .bind(crypto::fingerprint(&code))
    .bind(crypto::fingerprint(&token))
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return fail(tx, &t, limits).await;
    }
    audit(
        &mut tx,
        t.org_id,
        None,
        "OFFICER_CONSUMED",
        "officer_enrollment",
        t.id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"enrollment":token,"officer":true,"term":t.term_name,"role":t.role,
        "code_required":false,"password_required":false}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    enrollment: String,
}

pub(super) async fn start(
    auth: Auth,
    provider: Option<Extension<super::Google>>,
    peer: Peer,
    Input(input): Input<Start>,
) -> AuthResult {
    let Extension(_) = provider.ok_or(super::UNAVAILABLE)?;
    let mut tx = auth.pool.begin().await?;
    let t = Ticket::lock(&mut tx, &input.enrollment).await?;
    if !t.consumed {
        return Err(FAILED);
    }
    buckets(&mut tx, &t, peer).await?;
    let account = t.account(&mut tx).await?;
    let uri = if account.totp_secret.is_none() {
        // Resuming an unfinished setup replaces its temporary secret only.
        let (secret, uri) = auth.key.enroll(t.account_id, &t.email)?;
        sqlx::query("UPDATE officer_enrollments SET pending_secret=$2 WHERE id=$1")
            .bind(t.id)
            .bind(secret)
            .execute(&mut *tx)
            .await?;
        Some(uri)
    } else {
        None
    };
    tx.commit().await?;
    Ok(Json(
        json!({"officer_totp":true,"uri":uri,"expires_in":t.expires_in}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Confirm {
    enrollment: String,
    code: String,
}

pub(super) async fn confirm(
    auth: Auth,
    provider: Option<Extension<super::Google>>,
    peer: Peer,
    Input(input): Input<Confirm>,
) -> AuthResult {
    let Extension(_) = provider.ok_or(super::UNAVAILABLE)?;
    let mut tx = auth.pool.begin().await?;
    // Serialize grants with invites, delegation decisions and other activations.
    let (org, term): (Uuid, Uuid) = sqlx::query_as(
        "SELECT org_id,term_id FROM officer_enrollments WHERE
        enrollment_hash=$1 AND consumed_at IS NOT NULL AND token_until>clock_timestamp()",
    )
    .bind(crypto::fingerprint(&input.enrollment))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(FAILED)?;
    workspace::approval::allow_grant(&mut tx, org, term).await?;
    let t = Ticket::lock(&mut tx, &input.enrollment).await?;
    if !t.consumed {
        return Err(FAILED);
    }
    let limits = buckets(&mut tx, &t, peer).await?;
    let account = t.account(&mut tx).await?;
    let user = t.account_id;
    let secret = account
        .totp_secret
        .as_ref()
        .or(t.pending_secret.as_ref())
        .ok_or(FAILED)?;
    let Some(step) = auth
        .key
        .verify(user, secret, &input.code, account.last_totp_step)?
    else {
        return fail(tx, &t, limits).await;
    };
    if t.existing_account {
        sqlx::query("UPDATE users SET totp_secret=$2,last_totp_step=$3,privacy_consented_at=coalesce(privacy_consented_at,now())
            WHERE id=$1").bind(user).bind(secret).bind(step).execute(&mut *tx).await?;
        // Existing sessions must not silently gain a new office.
        sqlx::query("UPDATE sessions SET revoked_at=clock_timestamp() WHERE user_id=$1 AND revoked_at IS NULL")
            .bind(user).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM pending_totp WHERE session_id IN (SELECT id FROM sessions WHERE user_id=$1)")
            .bind(user).execute(&mut *tx).await?;
    } else {
        sqlx::query("INSERT INTO users(id,org_id,email,name,privacy_consented_at,totp_secret,last_totp_step)
            VALUES($1,$2,$3,$4,now(),$5,$6)").bind(user).bind(org).bind(&t.email).bind(&t.name).bind(secret)
            .bind(step).execute(&mut *tx).await?;
    }
    if !account.linked {
        sqlx::query("INSERT INTO google_identities(org_id,user_id,subject) VALUES($1,$2,$3)")
            .bind(org)
            .bind(user)
            .bind(&t.token_subject)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT INTO memberships(org_id,term_id,user_id,role) SELECT $1,$2,$3,$4
        WHERE NOT EXISTS(SELECT FROM memberships WHERE org_id=$1 AND term_id=$2 AND user_id=$3
        AND role=$4 AND revoked_at IS NULL)",
    )
    .bind(org)
    .bind(term)
    .bind(user)
    .bind(&t.role)
    .execute(&mut *tx)
    .await?;
    let updated=sqlx::query("UPDATE officer_enrollments SET activated_at=clock_timestamp(),pending_secret=NULL,
        enrollment_hash=NULL,token_subject=NULL,device_name=NULL WHERE id=$1 AND pending_until>clock_timestamp()
        AND EXISTS (SELECT FROM current_memberships WHERE org_id=$2 AND term_id=$3 AND user_id=$4 AND role=$5)")
        .bind(t.id).bind(org).bind(term).bind(user).bind(&t.role).execute(&mut *tx).await?;
    if updated.rows_affected() != 1 {
        return Err(FAILED);
    }
    audit(
        &mut tx,
        org,
        Some(user),
        "OFFICER_ACTIVATED",
        "officer_enrollment",
        t.id,
    )
    .await?;
    let login = sessions::issue(&mut tx, org, user, &t.device_name, true).await?;
    tx.commit().await?;
    Ok(login)
}

pub(super) mod security;
use axum::Json;
use core_types::OrgId;
use serde::Deserialize;
use serde_json::json;
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{Auth, AuthResult, FAILED, INVALID, Input, audit, crypto, nonempty, sessions};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    org_id: OrgId,
    email: String,
    password: String,
    device_name: String,
}

#[derive(FromRow)]
pub(super) struct Account {
    id: Uuid,
    org_id: Uuid,
    password_hash: Option<String>,
    totp_secret: Option<Vec<u8>>,
    last_totp_step: Option<i64>,
}

pub(super) async fn locked_account(db: &mut PgConnection, id: Uuid) -> AuthResult<Account> {
    sqlx::query_as(
        "SELECT id,org_id,CASE WHEN NOT EXISTS(SELECT FROM current_google_officers o WHERE o.user_id=users.id)
            THEN password_hash END AS password_hash,totp_secret,last_totp_step
        FROM users WHERE id=$1 AND disabled_at IS NULL
        AND (locked_until IS NULL OR locked_until <= clock_timestamp()) FOR NO KEY UPDATE",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(FAILED)
}

// Fail closed if a promotion made TOTP mandatory after the account was created.
async fn check_membership(db: &mut PgConnection, user: &Account) -> AuthResult<()> {
    let required: Option<bool> = sqlx::query_scalar(
        "SELECT bool_or(role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER'))
        FROM accessible_memberships WHERE org_id=$1 AND user_id=$2",
    )
    .bind(user.org_id)
    .bind(user.id)
    .fetch_one(db)
    .await?;
    match required {
        None => Err(FAILED),
        Some(true) if user.totp_secret.is_none() => Err(FAILED),
        _ => Ok(()),
    }
}

pub(super) async fn password(auth: Auth, Input(input): Input<Login>) -> AuthResult {
    let device = nonempty(&input.device_name, 80)?;
    let email = nonempty(&input.email, 254)?;
    if input.password.is_empty() || input.password.len() > 1024 {
        return Err(INVALID);
    }
    let org = Uuid::from(input.org_id);
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id,password_hash FROM users
        WHERE org_id=$1 AND lower(email)=lower($2) AND disabled_at IS NULL AND password_hash IS NOT NULL
        AND NOT EXISTS(SELECT FROM current_google_officers o WHERE o.user_id=users.id)
        AND (locked_until IS NULL OR locked_until <= clock_timestamp())",
    )
    .bind(org)
    .bind(email)
    .fetch_optional(&auth.pool)
    .await?;

    // Slow hashing runs outside a DB transaction. Then lock and recheck the
    // credential and lockout state so concurrent failures cannot skip a strike.
    let matches =
        crypto::matches_password(input.password, row.as_ref().map(|(_, h)| h.clone())).await?;
    let (id, hash) = row.ok_or(FAILED)?;
    let mut tx = auth.pool.begin().await?;
    let account = locked_account(&mut tx, id).await?;
    if account.org_id != org || account.password_hash.as_ref() != Some(&hash) {
        return Err(FAILED);
    }
    if !matches {
        return failure(tx, &account).await;
    }
    finish_first_factor(tx, account, device).await
}

// A Google subject can only select an explicitly linked, active account.
// Match the password flow's lockout, membership checks and TOTP challenge.
pub(super) async fn google(auth: &Auth, org: Uuid, subject: &str, device: &str) -> AuthResult {
    let mut tx = auth.pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "SELECT user_id FROM google_identities g WHERE org_id=$1 AND subject=$2
         AND NOT EXISTS (SELECT FROM current_memberships m WHERE (m.org_id,m.user_id)=(g.org_id,g.user_id)
           AND m.role NOT IN ('DEPT_LEAD','TREASURER')
           AND NOT EXISTS(SELECT FROM current_google_officers o WHERE o.user_id=m.user_id AND o.term_id=m.term_id))
         FOR SHARE OF g"
    )
    .bind(org).bind(subject).fetch_optional(&mut *tx).await?.ok_or(FAILED)?;
    let account = locked_account(&mut tx, id).await?;
    if account.org_id != org {
        return Err(FAILED);
    }
    finish_first_factor(tx, account, device).await
}

async fn finish_first_factor(
    mut tx: Transaction<'_, Postgres>,
    account: Account,
    device: &str,
) -> AuthResult {
    let (org, id) = (account.org_id, account.id);
    check_membership(&mut tx, &account).await?;

    let response = if account.totp_secret.is_some() {
        let challenge = crypto::token()?;
        sqlx::query(
            "INSERT INTO login_challenges (org_id,user_id,token_hash,device_name,created_by)
            VALUES($1,$2,$3,$4,$2) ON CONFLICT (org_id,user_id) DO UPDATE SET
            token_hash=excluded.token_hash,device_name=excluded.device_name,
            created_at=excluded.created_at,expires_at=excluded.expires_at",
        )
        .bind(org)
        .bind(id)
        .bind(crypto::fingerprint(&challenge))
        .bind(device)
        .execute(&mut *tx)
        .await?;
        audit(&mut tx, org, Some(id), "TOTP_REQUESTED", "user", id).await?;
        Json(json!({"totp_required":true,"challenge":challenge,"expires_in":300}))
    } else {
        sessions::issue(&mut tx, org, id, device, false).await?
    };
    tx.commit().await?;
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SecondFactor {
    challenge: String,
    code: String,
}

pub(super) async fn second_factor(auth: Auth, Input(input): Input<SecondFactor>) -> AuthResult {
    let hash = crypto::fingerprint(&input.challenge);
    let mut tx = auth.pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "SELECT user_id FROM login_challenges WHERE token_hash=$1 AND expires_at>clock_timestamp()",
    )
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(FAILED)?;
    let account = locked_account(&mut tx, id).await?;
    let device:String = sqlx::query_scalar("SELECT device_name FROM login_challenges
        WHERE token_hash=$1 AND org_id=$2 AND user_id=$3 AND expires_at>clock_timestamp() FOR UPDATE")
        .bind(hash).bind(account.org_id).bind(id).fetch_optional(&mut *tx).await?.ok_or(FAILED)?;
    check_membership(&mut tx, &account).await?;
    let secret = account.totp_secret.as_deref().ok_or(FAILED)?;
    let Some(step) = auth
        .key
        .verify(id, secret, &input.code, account.last_totp_step)?
    else {
        return failure(tx, &account).await;
    };
    sqlx::query("UPDATE users SET last_totp_step=$2 WHERE id=$1")
        .bind(id)
        .bind(step)
        .execute(&mut *tx)
        .await?;
    let response = sessions::issue(&mut tx, account.org_id, id, &device, true).await?;
    tx.commit().await?;
    Ok(response)
}

pub(super) async fn failure(mut tx: Transaction<'_, Postgres>, account: &Account) -> AuthResult {
    // A correct password alone does not clear failures on a two-factor account.
    let locked: bool = sqlx::query_scalar(
        "UPDATE users SET
        locked_until=CASE WHEN failed_attempts+1>=council_setting(org_id,'login_attempts')
            THEN clock_timestamp()+make_interval(mins=>council_setting(org_id,'lock_minutes')) END,
        failed_attempts=CASE WHEN failed_attempts+1>=council_setting(org_id,'login_attempts')
            THEN 0 ELSE failed_attempts+1 END
        WHERE id=$1 RETURNING locked_until IS NOT NULL",
    )
    .bind(account.id)
    .fetch_one(&mut *tx)
    .await?;
    if locked {
        sqlx::query("DELETE FROM login_challenges WHERE user_id=$1")
            .bind(account.id)
            .execute(&mut *tx)
            .await?;
    }
    let event = if locked {
        "LOGIN_LOCKED"
    } else {
        "LOGIN_FAILED"
    };
    audit(&mut tx, account.org_id, None, event, "user", account.id).await?;
    tx.commit().await?;
    Err(FAILED)
}

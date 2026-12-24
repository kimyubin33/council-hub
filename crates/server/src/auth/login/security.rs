use super::*;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::auth) enum Change {
    Password {
        password: String,
        new_password: String,
        code: Option<String>,
    },
    Enroll {
        password: String,
    },
    Confirm {
        code: String,
    },
}

pub(in crate::auth) async fn change(
    auth: Auth,
    session: sessions::Session,
    Input(input): Input<Change>,
) -> AuthResult {
    let id = session.user_id;
    let current = match &input {
        Change::Password {
            password,
            new_password,
            ..
        } => {
            if new_password.chars().count() < 10
                || new_password.len() > 1024
                || new_password == password
            {
                return Err(INVALID);
            }
            Some(password)
        }
        Change::Enroll { password } => Some(password),
        _ => None,
    };
    let checked = if let Some(p) = current {
        if p.is_empty() || p.len() > 1024 {
            return Err(INVALID);
        }
        let hash: String = sqlx::query_scalar(
            "SELECT password_hash FROM users WHERE id=$1 AND password_hash IS NOT NULL
              AND NOT EXISTS(SELECT FROM current_google_officers o WHERE o.user_id=$1)",
        )
        .bind(id)
        .fetch_optional(&auth.pool)
        .await?
        .ok_or(FAILED)?;
        Some((
            crypto::matches_password(p.clone(), Some(hash.clone())).await?,
            hash,
        ))
    } else {
        None
    };
    let new_hash = if let Change::Password {
        ref new_password, ..
    } = input
        && matches!(checked, Some((true, _)))
    {
        Some(crypto::hash_password(new_password.clone()).await?)
    } else {
        None
    };
    let mut tx = auth.pool.begin().await?;
    let account = locked_account(&mut tx, id).await?;
    if account.org_id!=session.org_id || !sqlx::query_scalar::<_,bool>("SELECT true FROM sessions WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL
        AND last_used_at>clock_timestamp()-make_interval(days=>council_setting(org_id,'session_days')) FOR UPDATE")
        .bind(session.id).bind(id).fetch_optional(&mut *tx).await?.unwrap_or(false){return Err(FAILED);}
    if let Some((ok, h)) = checked {
        if account.password_hash.as_ref() != Some(&h) {
            return Err(FAILED);
        }
        if !ok {
            return failure(tx, &account).await;
        }
    }
    let action = match input {
        Change::Enroll { .. } => {
            if account.totp_secret.is_some() {
                return Err(INVALID);
            }
            let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            let (secret, uri) = auth.key.enroll(id, &email)?;
            sqlx::query("INSERT INTO pending_totp VALUES($1,$2,clock_timestamp()+interval '5 minutes')
                ON CONFLICT(session_id) DO UPDATE SET secret=excluded.secret,expires_at=excluded.expires_at")
                .bind(session.id).bind(secret).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(Json(json!({"uri":uri})));
        }
        Change::Confirm { code } => {
            if account.totp_secret.is_some() {
                return Err(INVALID);
            }
            let secret:Vec<u8>=sqlx::query_scalar("SELECT secret FROM pending_totp WHERE session_id=$1 AND expires_at>clock_timestamp()")
                .bind(session.id).fetch_optional(&mut *tx).await?.ok_or(INVALID)?;
            let Some(step) = auth.key.verify(id, &secret, &code, None)? else {
                return failure(tx, &account).await;
            };
            sqlx::query("UPDATE users SET totp_secret=$2,last_totp_step=$3 WHERE id=$1")
                .bind(id)
                .bind(secret)
                .bind(step)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE sessions SET totp_verified=true WHERE id=$1")
                .bind(session.id)
                .execute(&mut *tx)
                .await?;
            "TOTP_ENABLED"
        }
        Change::Password { code, .. } => {
            if let Some(ref secret) = account.totp_secret {
                let code = code.ok_or(INVALID)?;
                let Some(step) = auth.key.verify(id, secret, &code, account.last_totp_step)? else {
                    return failure(tx, &account).await;
                };
                sqlx::query("UPDATE users SET last_totp_step=$2 WHERE id=$1")
                    .bind(id)
                    .bind(step)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query("UPDATE users SET password_hash=$2 WHERE id=$1")
                .bind(id)
                .bind(new_hash.ok_or(INVALID)?)
                .execute(&mut *tx)
                .await?;
            "PASSWORD_CHANGED"
        }
    };
    sqlx::query("UPDATE sessions SET revoked_at=clock_timestamp() WHERE user_id=$1 AND id<>$2 AND revoked_at IS NULL")
        .bind(id).bind(session.id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM login_challenges WHERE user_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM pending_totp WHERE session_id IN (SELECT id FROM sessions WHERE user_id=$1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    audit(&mut tx, account.org_id, Some(id), action, "user", id).await?;
    tx.commit().await?;
    Ok(Json(json!({"changed":true})))
}

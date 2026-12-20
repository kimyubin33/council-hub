use axum::{
    Json,
    extract::{FromRequestParts, Path},
    http::{header, request::Parts},
};
use core_types::{ErrorCode, SessionId};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use super::{Auth, AuthResult, INVALID, Input, UNAUTHORIZED, UNAVAILABLE, audit, crypto};
use crate::HttpError;

#[derive(FromRow)]
pub(super) struct Session {
    pub org_id: Uuid,
    pub user_id: Uuid,
    pub(super) id: Uuid,
}

impl FromRequestParts<Option<Auth>> for Session {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, auth: &Option<Auth>) -> AuthResult<Self> {
        let auth = auth.as_ref().ok_or(UNAVAILABLE)?;
        let mut headers = parts.headers.get_all(header::AUTHORIZATION).iter();
        let (scheme, token) = headers
            .next()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .ok_or(UNAUTHORIZED)?;
        if !scheme.eq_ignore_ascii_case("bearer") || token.len() != 43 || headers.next().is_some() {
            return Err(UNAUTHORIZED);
        }
        // A revoked or expired token cannot revive itself by touching last_used_at.
        sqlx::query_as("UPDATE sessions s SET last_used_at=GREATEST(s.last_used_at,clock_timestamp())
          FROM users u WHERE s.token_hash=$1 AND s.revoked_at IS NULL
            AND s.last_used_at > clock_timestamp() - make_interval(days=>council_setting(s.org_id,'session_days'))
            AND (u.org_id,u.id)=(s.org_id,s.user_id) AND u.disabled_at IS NULL
            AND EXISTS (SELECT FROM accessible_memberships m WHERE m.org_id=s.org_id AND m.user_id=s.user_id)
            AND (s.totp_verified OR (u.totp_secret IS NULL AND NOT EXISTS (
              SELECT FROM accessible_memberships m WHERE m.org_id=s.org_id AND m.user_id=s.user_id
              AND m.role IN ('PRESIDENT','VICE_PRESIDENT','TREASURER'))))
          RETURNING s.org_id,s.user_id,s.id")
            .bind(crypto::fingerprint(token)).fetch_optional(&auth.pool).await?.ok_or(UNAUTHORIZED)
    }
}

pub(super) async fn issue(
    db: &mut PgConnection,
    org: Uuid,
    user: Uuid,
    device: &str,
    verified: bool,
) -> AuthResult {
    if verified {
        super::workspace::approval::on_login(db, org, user).await?;
    }
    let token = crypto::token()?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions(org_id,user_id,token_hash,device_name,created_by,totp_verified)
        VALUES($1,$2,$3,$4,$2,$5) RETURNING id",
    )
    .bind(org)
    .bind(user)
    .bind(crypto::fingerprint(&token))
    .bind(device)
    .bind(verified)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query("UPDATE users SET failed_attempts=0,locked_until=NULL WHERE id=$1")
        .bind(user)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM login_challenges WHERE user_id=$1")
        .bind(user)
        .execute(&mut *db)
        .await?;
    audit(db, org, Some(user), "LOGIN", "session", id).await?;
    Ok(Json(
        json!({"token_type":"Bearer","token":token,"session_id":id,"org_id":org,"user_id":user}),
    ))
}

#[derive(FromRow)]
struct Device {
    id: Uuid,
    device_name: String,
    created_at: String,
    last_used_at: String,
    newer: bool,
}

pub(super) async fn list(auth: Auth, session: Session) -> AuthResult {
    let rows: Vec<Device> = sqlx::query_as("SELECT s.id,s.device_name,
        to_char(s.created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at,
        to_char(s.last_used_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS last_used_at,
        (s.created_at,s.id) > (me.created_at,me.id) AS newer
        FROM sessions s JOIN sessions me ON me.id=$3
        WHERE s.org_id=$1 AND s.user_id=$2 AND s.revoked_at IS NULL
        AND s.last_used_at > now()-make_interval(days=>council_setting(s.org_id,'session_days')) ORDER BY s.last_used_at DESC,s.id")
        .bind(session.org_id).bind(session.user_id).bind(session.id).fetch_all(&auth.pool).await?;
    let devices: Vec<Value> = rows
        .into_iter()
        .map(|d| {
            json!({
                "session_id":d.id,"device_name":d.device_name,"current":d.id==session.id,
                "created_at":d.created_at,"last_used_at":d.last_used_at,"new_login":d.newer
            })
        })
        .collect();
    Ok(Json(json!({"sessions":devices})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Revoke {
    session_id: SessionId,
}

pub(super) async fn revoke(
    auth: Auth,
    session: Session,
    Input(input): Input<Revoke>,
) -> AuthResult {
    end(auth, session, input.session_id.into()).await
}

pub(super) async fn revoke_path(
    auth: Auth,
    session: Session,
    Path(id): Path<String>,
) -> AuthResult {
    end(
        auth,
        session,
        id.parse::<SessionId>().map_err(|_| INVALID)?.into(),
    )
    .await
}

pub(super) async fn logout(auth: Auth, session: Session) -> AuthResult {
    let id = session.id;
    end(auth, session, id).await
}

async fn end(auth: Auth, session: Session, id: Uuid) -> AuthResult {
    let mut tx = auth.pool.begin().await?;
    let found: Option<Uuid> = sqlx::query_scalar(
        "UPDATE sessions SET revoked_at=coalesce(revoked_at,clock_timestamp())
        WHERE org_id=$1 AND user_id=$2 AND id=$3 AND revoked_at IS NULL RETURNING id",
    )
    .bind(session.org_id)
    .bind(session.user_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if found.is_none() {
        return Err(HttpError(ErrorCode::NotFound));
    }
    let action = if session.id == id {
        "LOGOUT"
    } else {
        "SESSION_REVOKED"
    };
    audit(
        &mut tx,
        session.org_id,
        Some(session.user_id),
        action,
        "session",
        id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"revoked":true})))
}

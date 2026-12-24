use axum::{Json, extract::Path};
use core_types::{DepartmentId, InviteId, Role, TermId};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use super::{
    Auth, AuthResult, CONFLICT, DENIED, FAILED, INTERNAL, INVALID, Input, audit, crypto, nonempty,
    sessions::Session,
};
use crate::HttpError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    term_id: TermId,
    email: String,
    role: Role,
    department_id: Option<DepartmentId>,
}

pub(super) fn email(value: &str) -> AuthResult<String> {
    let value = nonempty(value, 254)?;
    let (local, domain) = value.split_once('@').ok_or(INVALID)?;
    if !value.is_ascii()
        || value.contains([' ', ':'])
        || local.is_empty()
        || local.len() > 64
        || domain.contains('@')
        || !domain.contains('.')
        || domain.split('.').any(|s| {
            s.is_empty()
                || s.starts_with('-')
                || s.ends_with('-')
                || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(INVALID);
    }
    Ok(value.to_ascii_lowercase())
}

async fn role(db: &mut PgConnection, session: &Session, term: Uuid) -> AuthResult<String> {
    sqlx::query_scalar(
        "SELECT role FROM current_memberships
        WHERE org_id=$1 AND user_id=$2 AND term_id=$3 FOR SHARE",
    )
    .bind(session.org_id)
    .bind(session.user_id)
    .bind(term)
    .fetch_optional(db)
    .await?
    .ok_or(DENIED)
}

pub(super) async fn create(
    auth: Auth,
    session: Session,
    Input(proposal): Input<Proposal>,
) -> AuthResult {
    let mut tx = auth.pool.begin().await?;
    if role(&mut tx, &session, proposal.term_id.into()).await? != "ADMIN" {
        return Err(DENIED);
    }
    let invite = issue(&mut tx, session.org_id, Some(session.user_id), proposal).await?;
    tx.commit().await?;
    Ok(Json(invite))
}

async fn issue(
    db: &mut PgConnection,
    org: Uuid,
    actor: Option<Uuid>,
    proposal: Proposal,
) -> AuthResult<Value> {
    let address = email(&proposal.email)?;
    super::officers::check_invite(
        db,
        org,
        proposal.term_id.into(),
        &address,
        json!(proposal.role).as_str().ok_or(INTERNAL)?,
    )
    .await?;
    if matches!(proposal.role, Role::Treasurer | Role::DeptLead) != proposal.department_id.is_some()
    {
        return Err(INVALID);
    }
    let registered: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM users WHERE org_id=$1 AND lower(email)=$2)")
            .bind(org)
            .bind(&address)
            .fetch_one(&mut *db)
            .await?;
    if registered {
        return Err(CONFLICT);
    }
    sqlx::query("UPDATE invites SET revoked_at=now(),totp_secret=NULL
        WHERE org_id=$1 AND email=$2 AND expires_at<=now() AND accepted_at IS NULL AND revoked_at IS NULL")
        .bind(org).bind(&address).execute(&mut *db).await?;
    let token = crypto::token()?;
    let role_key = json!(proposal.role);
    let id:Uuid = sqlx::query_scalar("INSERT INTO invites(org_id,term_id,email,role,department_id,token_hash,created_by,bootstrap)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
        .bind(org).bind(Uuid::from(proposal.term_id)).bind(&address)
        .bind(role_key.as_str().ok_or(INTERNAL)?).bind(proposal.department_id.map(Uuid::from))
        .bind(crypto::fingerprint(&token)).bind(actor).bind(actor.is_none()).fetch_one(&mut *db).await?;
    audit(db, org, actor, "INVITE_CREATED", "invite", id).await?;
    // The fragment is read by the future client and never placed in an HTTP URL.
    Ok(
        json!({"invite_id":id,"email":address,"role":proposal.role,"org_id":org,"term_id":proposal.term_id,
        "token":token,"invite_link":format!("council://invite/{id}#{token}"),
        "requires_approval":actor.is_some(),"totp_required":proposal.role.requires_totp()}),
    )
}

#[derive(FromRow)]
struct Pending {
    id: Uuid,
    term_id: Uuid,
    department_id: Option<Uuid>,
    email: String,
    role: String,
    president_id: Option<Uuid>,
    vice_president_id: Option<Uuid>,
}

pub(super) async fn list(auth: Auth, session: Session) -> AuthResult {
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM current_memberships
        WHERE org_id=$1 AND user_id=$2 AND role IN ('ADMIN','PRESIDENT','VICE_PRESIDENT'))",
    )
    .bind(session.org_id)
    .bind(session.user_id)
    .fetch_one(&auth.pool)
    .await?;
    if !allowed {
        return Err(DENIED);
    }
    let rows:Vec<Pending> = sqlx::query_as("SELECT i.id,i.term_id,i.department_id,i.email,i.role,i.president_id,i.vice_president_id
        FROM invites i JOIN current_memberships me ON i.org_id=me.org_id AND i.term_id=me.term_id
        WHERE me.org_id=$1 AND me.user_id=$2 AND me.role IN ('ADMIN','PRESIDENT','VICE_PRESIDENT')
          AND NOT i.bootstrap AND i.accepted_at IS NULL AND i.revoked_at IS NULL AND i.expires_at>now()
        ORDER BY i.created_at DESC")
        .bind(session.org_id).bind(session.user_id).fetch_all(&auth.pool).await?;
    let invites:Vec<Value> = rows.into_iter().map(|i| json!({"invite_id":i.id,"term_id":i.term_id,
        "email":i.email,"role":i.role,"department_id":i.department_id,"president_approved":i.president_id.is_some(),
        "vice_president_approved":i.vice_president_id.is_some()})).collect();
    Ok(Json(json!({"invites":invites})))
}

fn invite_id(s: &str) -> AuthResult<Uuid> {
    s.parse::<InviteId>().map(Uuid::from).map_err(|_| INVALID)
}

pub(super) async fn approve(auth: Auth, session: Session, Path(value): Path<String>) -> AuthResult {
    let id = invite_id(&value)?;
    let mut tx = auth.pool.begin().await?;
    let term:Uuid = sqlx::query_scalar("SELECT term_id FROM invites WHERE org_id=$1 AND id=$2 AND NOT bootstrap
        AND created_by<>$3 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at>clock_timestamp() FOR UPDATE")
        .bind(session.org_id).bind(id).bind(session.user_id).fetch_optional(&mut *tx).await?.ok_or(DENIED)?;
    let president = match role(&mut tx, &session, term).await?.as_str() {
        "PRESIDENT" => true,
        "VICE_PRESIDENT" => false,
        _ => return Err(DENIED),
    };
    super::workspace::approval::allow_grant(&mut tx, session.org_id, term).await?;
    let ready: bool = sqlx::query_scalar(
        "UPDATE invites SET
        president_id=CASE WHEN $2 THEN $3 ELSE president_id END,
        vice_president_id=CASE WHEN $2 THEN vice_president_id ELSE $3 END
        WHERE id=$1 AND (CASE WHEN $2 THEN president_id ELSE vice_president_id END) IS NULL
        RETURNING president_id IS NOT NULL AND vice_president_id IS NOT NULL",
    )
    .bind(id)
    .bind(president)
    .bind(session.user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(CONFLICT)?;
    audit(
        &mut tx,
        session.org_id,
        Some(session.user_id),
        "INVITE_APPROVED",
        "invite",
        id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"approved":ready})))
}

#[derive(FromRow)]
struct Invite {
    id: Uuid,
    org_id: Uuid,
    term_id: Uuid,
    account_id: Uuid,
    email: String,
    role: String,
    department_id: Option<Uuid>,
    created_by: Option<Uuid>,
    president_id: Option<Uuid>,
    vice_president_id: Option<Uuid>,
    totp_secret: Option<Vec<u8>>,
}

async fn valid_invite(db: &mut PgConnection, id: Uuid, token: &str) -> AuthResult<Invite> {
    let invite: Invite = sqlx::query_as(
        "SELECT i.* FROM invites i JOIN terms t ON t.org_id=i.org_id AND t.id=i.term_id
        WHERE i.id=$1 AND i.token_hash=$2 AND i.accepted_at IS NULL AND i.revoked_at IS NULL
          AND i.expires_at>clock_timestamp() AND t.closed_at IS NULL
          AND (now() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on
        FOR UPDATE OF i FOR SHARE OF t",
    )
    .bind(id)
    .bind(crypto::fingerprint(token))
    .fetch_optional(&mut *db)
    .await?
    .ok_or(FAILED)?;
    // Recheck current mandates at redemption, including the administrator's.
    if let Some(admin) = invite.created_by {
        for (user, expected) in [
            (admin, "ADMIN"),
            (invite.president_id.ok_or(DENIED)?, "PRESIDENT"),
            (invite.vice_president_id.ok_or(DENIED)?, "VICE_PRESIDENT"),
        ] {
            let valid: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM current_memberships
                WHERE org_id=$1 AND term_id=$2 AND user_id=$3 AND role=$4 FOR SHARE",
            )
            .bind(invite.org_id)
            .bind(invite.term_id)
            .bind(user)
            .bind(expected)
            .fetch_optional(&mut *db)
            .await?;
            if valid.is_none() {
                return Err(DENIED);
            }
        }
    }
    Ok(invite)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Enroll {
    token: String,
}

pub(super) async fn enroll(
    auth: Auth,
    Path(value): Path<String>,
    Input(input): Input<Enroll>,
) -> AuthResult {
    let mut tx = auth.pool.begin().await?;
    let invite = valid_invite(&mut tx, invite_id(&value)?, &input.token).await?;
    let (encrypted, uri) = auth.key.enroll(invite.account_id, &invite.email)?;
    sqlx::query("UPDATE invites SET totp_secret=$1 WHERE id=$2")
        .bind(encrypted)
        .bind(invite.id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut tx,
        invite.org_id,
        None,
        "TOTP_SETUP",
        "invite",
        invite.id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"otpauth_url":uri})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Accept {
    token: String,
    name: String,
    password: String,
    privacy_consent: bool,
    totp_code: Option<String>,
}

pub(super) async fn accept(
    auth: Auth,
    Path(value): Path<String>,
    Input(input): Input<Accept>,
) -> AuthResult {
    let name = nonempty(&input.name, 80)?;
    if !input.privacy_consent || input.password.chars().count() < 10 || input.password.len() > 1024
    {
        return Err(INVALID);
    }
    let mut tx = auth.pool.begin().await?;
    let invite = valid_invite(&mut tx, invite_id(&value)?, &input.token).await?;
    let role: Role = serde_json::from_value(json!(invite.role)).map_err(|_| INTERNAL)?;
    let step = match (&invite.totp_secret, input.totp_code.as_deref()) {
        (Some(secret), Some(code)) => Some(
            auth.key
                .verify(invite.account_id, secret, code, None)?
                .ok_or(FAILED)?,
        ),
        (None, None) if !role.requires_totp() => None,
        _ => return Err(INVALID),
    };
    let hash = crypto::hash_password(input.password).await?;
    let user = invite.account_id;
    let org = invite.org_id;
    super::workspace::approval::allow_grant(&mut tx, org, invite.term_id).await?;
    super::officers::check_invite(&mut tx, org, invite.term_id, &invite.email, &invite.role)
        .await?;
    if let Some(dept) = invite.department_id {
        super::workspace::join::check_capacity(&mut tx, org, invite.term_id, dept).await?;
    }
    let changed = sqlx::query(
        "UPDATE invites SET accepted_at=clock_timestamp(),totp_secret=NULL
        WHERE id=$1 AND accepted_at IS NULL AND expires_at>clock_timestamp()",
    )
    .bind(invite.id)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(FAILED);
    }
    sqlx::query("INSERT INTO users(id,org_id,email,name,password_hash,privacy_consented_at,totp_secret,last_totp_step,created_by)
        VALUES ($1,$2,$3,$4,$5,now(),$6,$7,$8)")
        .bind(user).bind(org).bind(&invite.email).bind(name).bind(hash)
        .bind(invite.totp_secret).bind(step).bind(invite.created_by).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO memberships(org_id,term_id,user_id,role,department_id,created_by)
        VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(org)
    .bind(invite.term_id)
    .bind(user)
    .bind(invite.role)
    .bind(invite.department_id)
    .bind(invite.created_by)
    .execute(&mut *tx)
    .await?;
    audit(
        &mut tx,
        org,
        Some(user),
        "INVITE_ACCEPTED",
        "invite",
        invite.id,
    )
    .await?;
    audit(
        &mut tx,
        org,
        invite.created_by,
        "ACCOUNT_CREATED",
        "user",
        user,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"org_id":org,"term_id":invite.term_id,"user_id":user,"totp_enabled":step.is_some()}),
    ))
}

/// Local operator command only. No public endpoint can create bootstrap invites.
pub async fn bootstrap_dev(pool: &PgPool) -> Result<Value, HttpError> {
    let mut tx = pool.begin().await?;
    let super::development::Council {
        org,
        term,
        departments,
    } = super::development::provision(&mut tx).await?;
    let mut invites = Vec::new();
    for (role, email) in [
        (Role::Admin, "admin@example.test"),
        (Role::President, "president@example.test"),
        (Role::VicePresident, "vice@example.test"),
    ] {
        invites.push(
            issue(
                &mut tx,
                org,
                None,
                Proposal {
                    term_id: term.try_into().map_err(|_| INTERNAL)?,
                    role,
                    email: email.into(),
                    department_id: None,
                },
            )
            .await?,
        );
    }
    tx.commit().await?;
    Ok(json!({"org_id":org,"term_id":term,"departments":departments,"invites":invites}))
}

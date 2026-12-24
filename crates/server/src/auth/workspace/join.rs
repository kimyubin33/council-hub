//! Registration credentials are short lived and never accepted by Session.
use super::*;
use crate::auth::{
    CONFLICT, FAILED, Google, Input, UNAVAILABLE, audit, crypto, login, nonempty, sessions,
};
use axum::routing::post;
use sqlx::PgConnection;

mod review;
pub(in crate::auth) use review::check_capacity;
const CONSENT: &str = "team-v1";

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .route("/api/v1/join-requests", read(review::inbox).post(apply))
        .route("/api/v1/join-requests/mine", get(mine))
        .route("/api/v1/join-requests/{join_id}/cancel", post(cancel))
        .route(
            "/api/v1/join-requests/{join_id}/decision",
            post(review::decide),
        )
        .route("/api/v1/enrollment/finish", post(finish))
        .route("/api/v1/enrollment/logout", post(logout))
}

#[derive(FromRow)]
struct Ticket {
    ttl: i32,
    org_id: Uuid,
    term_id: Uuid,
    subject: String,
    email: String,
    device_name: String,
    term: String,
    pending_secret: Option<Vec<u8>>,
}

struct Pending {
    auth: Auth,
    tx: Transaction<'static, Postgres>,
    t: Ticket,
}

impl FromRequestParts<Option<Auth>> for Pending {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Option<Auth>) -> AuthResult<Self> {
        let auth = state.as_ref().ok_or(UNAVAILABLE)?.clone();
        if parts.extensions.get::<Google>().is_none() {
            return Err(UNAVAILABLE);
        }
        let mut headers = parts.headers.get_all("authorization").iter();
        let token = headers
            .next()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(UNAUTHORIZED)?;
        if token.len() != 43 || headers.next().is_some() {
            return Err(UNAUTHORIZED);
        }
        let mut tx = auth.pool.begin().await?;
        let t = lock(&mut tx, token).await?;
        Ok(Self { auth, tx, t })
    }
}

async fn lock(db: &mut PgConnection, token: &str) -> AuthResult<Ticket> {
    sqlx::query_as(
        "SELECT jt.*,t.name AS term,
        greatest(1,floor(extract(epoch FROM jt.expires_at-clock_timestamp())))::integer AS ttl
        FROM join_tickets jt JOIN terms t ON (t.org_id,t.id)=(jt.org_id,jt.term_id)
        WHERE jt.token_hash=$1 AND jt.expires_at>clock_timestamp() AND t.closed_at IS NULL
        AND (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on
        FOR UPDATE OF jt FOR SHARE OF t",
    )
    .bind(crypto::fingerprint(token))
    .fetch_optional(db)
    .await?
    .ok_or(UNAUTHORIZED)
}

pub(in crate::auth) async fn begin(
    auth: &Auth,
    org: Uuid,
    sub: &str,
    email: &str,
    device: &str,
) -> AuthResult<Option<Json<Value>>> {
    let mut tx = auth.pool.begin().await?;
    let known:Option<bool>=sqlx::query_scalar(
        "SELECT u.totp_secret IS NULL AND u.disabled_at IS NULL AND EXISTS(
            SELECT FROM join_requests j JOIN memberships m ON (m.term_id,m.user_id)=(j.term_id,j.user_id)
            JOIN terms t ON t.id=m.term_id WHERE j.user_id=u.id AND j.subject=g.subject
            AND j.state='approved' AND j.role='TREASURER' AND m.role=j.role AND m.revoked_at IS NULL
            AND t.closed_at IS NULL AND (now() AT TIME ZONE 'Asia/Seoul')::date BETWEEN t.starts_on AND t.ends_on)
         FROM google_identities g JOIN users u ON u.id=g.user_id WHERE g.org_id=$1 AND g.subject=$2")
         .bind(org).bind(sub).fetch_optional(&mut *tx).await?;
    if known == Some(false) {
        return Ok(None);
    }
    let terms:Vec<Uuid>=sqlx::query_scalar("SELECT id FROM terms WHERE org_id=$1 AND closed_at IS NULL
        AND (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date BETWEEN starts_on AND ends_on LIMIT 2")
        .bind(org).fetch_all(&mut *tx).await?;
    let [term] = terms.as_slice() else {
        return Err(FAILED);
    };
    let address = crate::auth::invites::email(email)?;
    if known.is_none() {
        eligible(&mut tx, org, *term, sub, &address).await?;
    }
    let token = crypto::token()?;
    sqlx::query("DELETE FROM join_tickets WHERE expires_at<=clock_timestamp()")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO join_tickets(org_id,term_id,subject,email,device_name,token_hash,expires_at)
        SELECT $1,$2,$3,$4,$5,$6,least(clock_timestamp()+interval '10 minutes',
            (ends_on+1)::timestamp AT TIME ZONE 'Asia/Seoul') FROM terms WHERE id=$2 AND org_id=$1
        ON CONFLICT(org_id,term_id,subject) DO UPDATE SET email=excluded.email,device_name=excluded.device_name,
        token_hash=excluded.token_hash,expires_at=excluded.expires_at,pending_secret=NULL")
        .bind(org).bind(term).bind(sub).bind(address).bind(device).bind(crypto::fingerprint(&token)).execute(&mut *tx).await?;
    let t = lock(&mut tx, &token).await?;
    let mut v = status(&mut tx, &t).await?;
    v["enrollment"] = json!(token);
    tx.commit().await?;
    Ok(Some(Json(v)))
}

async fn eligible(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
    sub: &str,
    email: &str,
) -> AuthResult<()> {
    // Existing users, including dismissed users, must not acquire a second identity.
    let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM users WHERE org_id=$1 AND lower(email)=$4)
        OR EXISTS(SELECT FROM google_identities WHERE org_id=$1 AND subject=$3)
        OR EXISTS(SELECT FROM officer_enrollments WHERE org_id=$1 AND term_id=$2 AND revoked_at IS NULL
            AND (email=$4 OR expected_subject=$3 OR bound_subject=$3))
        OR EXISTS(SELECT FROM invites WHERE org_id=$1 AND email=$4 AND accepted_at IS NULL AND revoked_at IS NULL
            AND expires_at>clock_timestamp())")
        .bind(org).bind(term).bind(sub).bind(email).fetch_one(db).await?;
    if reserved { Err(FAILED) } else { Ok(()) }
}

async fn status(db: &mut PgConnection, t: &Ticket) -> AuthResult<Value> {
    let item:Option<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'version',version,'name',name,
        'department_id',department_id,'department',department_name,'role',role,'reason',reason,
        'expires',to_char(expires_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
        'state',CASE WHEN state='pending' AND expires_at<=clock_timestamp() THEN 'expired' ELSE state END)
        FROM join_requests WHERE org_id=$1 AND term_id=$2 AND subject=$3 ORDER BY submitted_at DESC,id DESC LIMIT 1")
        .bind(t.org_id).bind(t.term_id).bind(&t.subject).fetch_optional(&mut *db).await?;
    let mut v = item.unwrap_or_else(|| json!({"state":"new"}));
    v["team"] = json!(true);
    v["term"] = json!(t.term);
    v["email"] = json!(t.email);
    v["expires_in"] = json!(t.ttl);
    if !matches!(v["state"].as_str(), Some("pending" | "approved")) {
        v["consent_version"] = json!(CONSENT);
        v["departments"]=json!(sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'name',name)
            FROM departments WHERE org_id=$1 AND term_id=$2 AND name IN ('기획부','체육부','홍보부','총무부') ORDER BY name")
            .bind(t.org_id).bind(t.term_id).fetch_all(db).await?);
    }
    Ok(v)
}
async fn mine(mut p: Pending) -> AuthResult {
    Ok(Json(status(&mut p.tx, &p.t).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Application {
    name: String,
    department_id: Uuid,
    consent: bool,
    consent_version: String,
}

fn department_role(department: &str) -> AuthResult<&'static str> {
    match department {
        "총무부" => Ok("TREASURER"),
        "기획부" | "체육부" | "홍보부" => Ok("DEPT_LEAD"),
        _ => Err(INVALID),
    }
}
async fn apply(mut p: Pending, Input(input): Input<Application>) -> AuthResult {
    if !input.consent || input.consent_version != CONSENT {
        return Err(INVALID);
    }
    let name = nonempty(&input.name, 80)?;
    let t = &p.t;
    let db = &mut *p.tx;
    eligible(db, t.org_id, t.term_id, &t.subject, &t.email).await?;
    let dept: String = sqlx::query_scalar(
        "SELECT name FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3 FOR SHARE",
    )
    .bind(t.org_id)
    .bind(t.term_id)
    .bind(input.department_id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or(INVALID)?;
    let role = department_role(&dept)?;
    sqlx::query("UPDATE join_requests SET state='expired',resolved_at=clock_timestamp(),version=version+1
        WHERE org_id=$1 AND term_id=$2 AND subject=$3 AND state='pending' AND expires_at<=clock_timestamp()")
        .bind(t.org_id).bind(t.term_id).bind(&t.subject).execute(&mut *db).await?;
    let id:Uuid=sqlx::query_scalar("INSERT INTO join_requests(org_id,term_id,subject,email,name,department_id,
        department_name,role,consent_version,expires_at)
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,least(clock_timestamp()+interval '7 days',
        (ends_on+1)::timestamp AT TIME ZONE 'Asia/Seoul') FROM terms WHERE org_id=$1 AND id=$2 RETURNING id")
        .bind(t.org_id).bind(t.term_id).bind(&t.subject).bind(&t.email).bind(name).bind(input.department_id)
        .bind(dept).bind(role).bind(CONSENT).fetch_one(&mut *db).await?;
    audit(db, t.org_id, None, "JOIN_REQUESTED", "join_request", id).await?;
    let v = status(db, t).await?;
    p.tx.commit().await?;
    Ok(Json(v))
}

async fn cancel(mut p: Pending, Path(id): Path<Uuid>) -> AuthResult {
    let t = &p.t;
    let res=sqlx::query("UPDATE join_requests SET state='cancelled',resolved_at=clock_timestamp(),version=version+1
        WHERE id=$1 AND org_id=$2 AND term_id=$3 AND subject=$4 AND state='pending' AND expires_at>clock_timestamp()")
        .bind(id).bind(t.org_id).bind(t.term_id).bind(&t.subject).execute(&mut *p.tx).await?;
    if res.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    audit(
        &mut p.tx,
        t.org_id,
        None,
        "JOIN_CANCELLED",
        "join_request",
        id,
    )
    .await?;
    let v = status(&mut p.tx, t).await?;
    p.tx.commit().await?;
    Ok(Json(v))
}
async fn remove(p: &mut Pending) -> AuthResult<()> {
    sqlx::query("DELETE FROM join_tickets WHERE org_id=$1 AND term_id=$2 AND subject=$3")
        .bind(p.t.org_id)
        .bind(p.t.term_id)
        .bind(&p.t.subject)
        .execute(&mut *p.tx)
        .await?;
    Ok(())
}
async fn logout(mut p: Pending) -> AuthResult {
    remove(&mut p).await?;
    p.tx.commit().await?;
    Ok(Json(json!({"logged_out":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    code: Option<String>,
}

async fn finish(mut p: Pending, Input(input): Input<Finish>) -> AuthResult {
    let t = &p.t;
    let (org, term) = (t.org_id, t.term_id);
    let (user, treasurer, enrolled): (Uuid, bool, bool) = sqlx::query_as(
        "SELECT u.id,m.role='TREASURER',u.totp_secret IS NOT NULL
         FROM join_requests j JOIN users u ON (u.org_id,u.id)=(j.org_id,j.user_id)
         JOIN google_identities g ON (g.org_id,g.user_id,g.subject)=(j.org_id,j.user_id,j.subject)
         JOIN memberships m ON (m.org_id,m.term_id,m.user_id,m.department_id,m.role)=
            (j.org_id,j.term_id,j.user_id,j.department_id,j.role)
         WHERE j.org_id=$1 AND j.term_id=$2 AND j.subject=$3 AND j.state='approved'
         AND m.revoked_at IS NULL AND u.disabled_at IS NULL
         AND (u.locked_until IS NULL OR u.locked_until<=clock_timestamp())
         FOR SHARE OF m,g FOR NO KEY UPDATE OF u",
    )
    .bind(org)
    .bind(term)
    .bind(&t.subject)
    .fetch_optional(&mut *p.tx)
    .await?
    .ok_or(DENIED)?;
    if treasurer && !enrolled {
        if let Some(code) = input.code {
            approval::allow_grant(&mut p.tx, org, term).await?;
            let secret = t.pending_secret.as_deref().ok_or(INVALID)?;
            let Some(step) = p.auth.key.verify(user, secret, &code, None)? else {
                let acct = login::locked_account(&mut p.tx, user).await?;
                // Distinguish an invalid code from an expired enrollment bearer.
                return login::failure(p.tx, &acct)
                    .await
                    .map_err(|err| if err.0 == FAILED.0 { INVALID } else { err });
            };
            sqlx::query("UPDATE users SET totp_secret=$2,last_totp_step=$3 WHERE id=$1")
                .bind(user)
                .bind(secret)
                .bind(step)
                .execute(&mut *p.tx)
                .await?;
            audit(
                &mut p.tx,
                org,
                Some(user),
                "JOIN_TOTP_CONFIRMED",
                "user",
                user,
            )
            .await?;
            let result = sessions::issue(&mut p.tx, org, user, &t.device_name, true).await?;
            remove(&mut p).await?;
            p.tx.commit().await?;
            return Ok(result);
        }
        let (encrypted, uri) = p.auth.key.enroll(user, &t.email)?;
        let ttl:i32=sqlx::query_scalar("UPDATE join_tickets SET pending_secret=$4 WHERE org_id=$1 AND term_id=$2
            AND subject=$3 RETURNING greatest(1,floor(extract(epoch FROM expires_at-clock_timestamp())))::integer")
            .bind(org).bind(term).bind(&t.subject).bind(encrypted).fetch_one(&mut *p.tx).await?;
        p.tx.commit().await?;
        return Ok(Json(
            json!({"team":true,"state":"setup","term":t.term,"uri":uri,"expires_in":ttl}),
        ));
    }
    if input.code.is_some() {
        return Err(INVALID);
    }
    remove(&mut p).await?;
    p.tx.commit().await?;
    login::google(&p.auth, org, &p.t.subject, &p.t.device_name).await
}

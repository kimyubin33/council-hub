use super::*;
use sqlx::PgPool;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    org_id: Uuid,
    term_id: Uuid,
    role: String,
    name: String,
    email: String,
    google_subject: Option<String>,
    #[serde(default)]
    reissue: bool,
}

/// For an empty local database. Does not grant either role or create users.
pub async fn officer_trial(pool: &PgPool) -> AuthResult<Value> {
    let mut tx = pool.begin().await?;
    let org = crate::auth::development::provision(&mut tx).await?;
    tx.commit().await?;
    Ok(json!({"org_id":org.org,"term_id":org.term}))
}

/// Operator CLI only. Neither the public router nor an app role can issue codes.
pub async fn issue_officer(pool: &PgPool, input: &str) -> AuthResult<Value> {
    let r: Request = serde_json::from_str(input).map_err(|_| INVALID)?;
    let (org, term) = (r.org_id, r.term_id);
    if !matches!(r.role.as_str(), "PRESIDENT" | "VICE_PRESIDENT") {
        return Err(INVALID);
    }
    let email = super::super::invites::email(&r.email)?;
    let name = nonempty(&r.name, 80)?;
    if let Some(sub) = &r.google_subject
        && (nonempty(sub, 255)? != sub || sub.chars().any(char::is_whitespace))
    {
        return Err(INVALID);
    }
    let mut tx = pool.begin().await?;
    workspace::approval::allow_grant(&mut tx, org, term).await?;
    let title:String=sqlx::query_scalar("SELECT name FROM terms WHERE org_id=$1 AND id=$2 AND closed_at IS NULL
        AND (clock_timestamp() AT TIME ZONE 'Asia/Seoul')::date BETWEEN starts_on AND ends_on FOR SHARE")
        .bind(org).bind(term).fetch_optional(&mut *tx).await?.ok_or(DENIED)?;
    let user: Option<(Uuid, bool, Option<String>)> = sqlx::query_as(
        "SELECT u.id,u.disabled_at IS NULL,g.subject FROM users u LEFT JOIN google_identities g
         ON (u.org_id,u.id)=(g.org_id,g.user_id) WHERE u.org_id=$1 AND lower(u.email)=$2",
    )
    .bind(org)
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let expected = match &user {
        Some((_, false, _)) => return Err(DENIED),
        Some((_, _, Some(s))) => {
            if r.google_subject.as_ref().is_some_and(|v| v != s) {
                return Err(CONFLICT);
            }
            Some(s.clone())
        }
        _ => r.google_subject,
    };
    let account = user.as_ref().map(|u| u.0).unwrap_or_else(Uuid::now_v7);
    let conflict:bool=sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM memberships WHERE org_id=$1 AND term_id=$2
            AND (role=$3 OR user_id=$4) AND (revoked_at IS NOT NULL OR role<>$3 OR user_id<>$4))
        OR EXISTS (SELECT FROM google_identities WHERE org_id=$1 AND subject=$5 AND user_id<>$4)
        OR EXISTS (SELECT FROM invites WHERE org_id=$1 AND accepted_at IS NULL AND revoked_at IS NULL
            AND expires_at>clock_timestamp() AND (email=$6 OR (term_id=$2 AND role=$3)))
        OR (SELECT count(*) FROM officer_enrollments WHERE org_id=$1 AND term_id=$2 AND role=$3
            AND issued_at>clock_timestamp()-interval '15 minutes')>=5")
        .bind(org).bind(term).bind(&r.role).bind(account).bind(&expected).bind(&email)
        .fetch_one(&mut *tx).await?;
    if conflict {
        return Err(CONFLICT);
    }
    if r.reissue {
        let old:Uuid=sqlx::query_scalar("UPDATE officer_enrollments SET revoked_at=clock_timestamp(),
            code_hash=NULL,enrollment_hash=NULL,token_subject=NULL,device_name=NULL,pending_secret=NULL
            WHERE org_id=$1 AND term_id=$2 AND role=$3 AND email=$4 AND activated_at IS NULL
            AND revoked_at IS NULL AND expected_subject IS NOT DISTINCT FROM $5 RETURNING id")
            .bind(org).bind(term).bind(&r.role).bind(&email).bind(&expected)
            .fetch_optional(&mut *tx).await?.ok_or(CONFLICT)?;
        audit(
            &mut tx,
            org,
            None,
            "OFFICER_REVOKED",
            "officer_enrollment",
            old,
        )
        .await?;
    }
    let code = crypto::officer_code()?;
    let (id,expires):(Uuid,String)=sqlx::query_as("INSERT INTO officer_enrollments
        (org_id,term_id,role,email,name,account_id,existing_account,expected_subject,code_hash,expires_at)
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,LEAST(clock_timestamp()+interval '24 hours',
            (ends_on+1)::timestamp AT TIME ZONE 'Asia/Seoul') FROM terms WHERE id=$2 AND org_id=$1
        RETURNING id,expires_at::text")
        .bind(org).bind(term).bind(&r.role).bind(&email).bind(name).bind(account).bind(user.is_some())
        .bind(expected).bind(crypto::fingerprint(&code)).fetch_one(&mut *tx).await?;
    audit(
        &mut tx,
        org,
        None,
        "OFFICER_ISSUED",
        "officer_enrollment",
        id,
    )
    .await?;
    tx.commit().await?;
    Ok(json!({"id":id,"term":title,"role":r.role,"email":email,"code":code,"expires_at":expires}))
}

// The caller holds the same term lock as the operator command.
pub(in crate::auth) async fn check_invite(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
    email: &str,
    role: &str,
) -> AuthResult<()> {
    let reserved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM officer_enrollments WHERE org_id=$1 AND term_id=$2
         AND (role=$3 OR email=$4) AND revoked_at IS NULL)",
    )
    .bind(org)
    .bind(term)
    .bind(role)
    .bind(email)
    .fetch_one(db)
    .await?;
    if reserved { Err(CONFLICT) } else { Ok(()) }
}

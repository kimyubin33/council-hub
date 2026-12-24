use super::*;
use core_types::rules::{DRAFT, parse};

async fn officer(a: &mut Actor) -> AuthResult<()> {
    if a.member.archived || !matches!(a.member.role, Role::President | Role::VicePresident) {
        return Err(DENIED);
    }
    let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM current_google_officers o
        JOIN sessions s ON (s.org_id,s.user_id)=(o.org_id,o.user_id) WHERE o.org_id=$1 AND o.term_id=$2
        AND o.user_id=$3 AND s.id=$4 AND s.totp_verified AND s.revoked_at IS NULL)")
        .bind(a.org()).bind(a.term()).bind(a.user()).bind(a.session_id).fetch_one(&mut *a.tx).await?;
    if allowed { Ok(()) } else { Err(DENIED) }
}

pub(super) async fn inbox(mut a: Actor) -> AuthResult {
    officer(&mut a).await?;
    let (org, term) = (a.org(), a.term());
    let acting = approval::acting(&mut a.tx, org, term).await?;
    let list:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
        'id',j.id,'version',j.version,'name',j.name,'email',j.email,'department',j.department_name,
        'role',j.role,'submitted',to_char(j.submitted_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),
        'reason',j.reason,'reviewer',u.name,'reviewer_role',j.reviewer_role,
        'state',CASE WHEN j.state='pending' AND j.expires_at<=clock_timestamp() THEN 'expired' ELSE j.state END)
        FROM join_requests j LEFT JOIN users u ON u.id=j.reviewed_by WHERE j.org_id=$1 AND j.term_id=$2
        ORDER BY (j.state='pending' AND j.expires_at>clock_timestamp()) DESC,j.submitted_at DESC")
        .bind(org).bind(term).fetch_all(&mut *a.tx).await?;
    Ok(Json(json!({"requests":list,"acting":acting})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    version: i32,
    action: String,
    reason: Option<String>,
}

#[derive(FromRow)]
struct ApplicationRow {
    subject: String,
    email: String,
    name: String,
    role: String,
    department_id: Uuid,
    department_name: String,
}
fn limit(source: &str) -> AuthResult<i64> {
    let book = parse(source).map_err(|_| CONFLICT)?;
    let rule = book.find("bylaw-1").ok_or(CONFLICT)?;
    let line = rule.text.replace(['*', ' '], "");
    line.split_once("각부서에부장")
        .and_then(|(_, v)| v.split_once('명'))
        .and_then(|(s, _)| s.parse().ok())
        .filter(|n| *n > 0)
        .ok_or(CONFLICT)
}

pub(in crate::auth) async fn check_capacity(
    db: &mut PgConnection,
    org: Uuid,
    term: Uuid,
    dept: Uuid,
) -> AuthResult<()> {
    let source: Option<String> = sqlx::query_scalar(
        "SELECT source FROM rule_versions WHERE org_id=$1
        AND effective_at<=clock_timestamp() ORDER BY edition DESC LIMIT 1",
    )
    .bind(org)
    .fetch_optional(&mut *db)
    .await?;
    let cap = limit(source.as_deref().unwrap_or(DRAFT))?;
    let filled: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memberships WHERE org_id=$1 AND term_id=$2
        AND department_id=$3 AND revoked_at IS NULL",
    )
    .bind(org)
    .bind(term)
    .bind(dept)
    .fetch_one(db)
    .await?;
    if filled >= cap { Err(CONFLICT) } else { Ok(()) }
}

async fn approve(a: &mut Actor, item: &ApplicationRow) -> AuthResult<Uuid> {
    let (org, term, actor) = (a.org(), a.term(), a.user());
    let db = &mut *a.tx;
    eligible(db, org, term, &item.subject, &item.email)
        .await
        .map_err(|err| if err.0 == FAILED.0 { CONFLICT } else { err })?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM departments WHERE org_id=$1 AND term_id=$2 AND id=$3 FOR UPDATE",
    )
    .bind(org)
    .bind(term)
    .bind(item.department_id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or(CONFLICT)?;
    if name != item.department_name || department_role(&name)? != item.role {
        return Err(CONFLICT);
    }
    check_capacity(db, org, term, item.department_id).await?;
    let user: Uuid = sqlx::query_scalar(
        "INSERT INTO users(org_id,email,name,created_by,privacy_consented_at)
        SELECT $1,$2,$3,$4,submitted_at FROM join_requests WHERE id=$5 RETURNING id",
    )
    .bind(org)
    .bind(&item.email)
    .bind(&item.name)
    .bind(actor)
    .bind(a.target.join_id)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query("INSERT INTO google_identities(org_id,user_id,subject) VALUES($1,$2,$3)")
        .bind(org)
        .bind(user)
        .bind(&item.subject)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO memberships(org_id,term_id,user_id,role,department_id,created_by) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(org).bind(term).bind(user).bind(&item.role).bind(item.department_id).bind(actor).execute(db).await?;
    Ok(user)
}

pub(super) async fn decide(mut a: Actor, req: Request) -> AuthResult {
    officer(&mut a).await?;
    let (org, term, actor) = (a.org(), a.term(), a.user());
    let id = a.target.join_id.ok_or(INVALID)?;
    let key = request_key(req.headers())?;
    let body = calendar::body(req).await?;
    let retry = approval::replay::Submission::with_tag(
        key,
        "Join",
        &format!("/api/v1/join-requests/{id}/decision"),
        &body,
    )?;
    let decision: Decision = serde_json::from_value(body).map_err(|_| INVALID)?;
    let accept = match decision.action.as_str() {
        "approve" if decision.reason.is_none() => true,
        "reject"
            if matches!(
                decision.reason.as_deref(),
                Some("roster" | "department" | "duplicate" | "capacity")
            ) =>
        {
            false
        }
        _ => return Err(INVALID),
    };
    approval::allow_grant(&mut a.tx, org, term).await?;
    if let Some(receipt) = retry.previous(&mut a).await? {
        return Ok(Json(receipt));
    }
    let item: ApplicationRow = sqlx::query_as(
        "SELECT * FROM join_requests WHERE id=$1 AND org_id=$2 AND term_id=$3
        AND version=$4 AND state='pending' AND expires_at>clock_timestamp() FOR UPDATE",
    )
    .bind(id)
    .bind(org)
    .bind(term)
    .bind(decision.version)
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(CONFLICT)?;
    let same: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM google_identities WHERE org_id=$1 AND user_id=$2
        AND subject=$3) OR EXISTS(SELECT FROM users WHERE id=$2 AND lower(email)=$4)",
    )
    .bind(org)
    .bind(actor)
    .bind(&item.subject)
    .bind(&item.email)
    .fetch_one(&mut *a.tx)
    .await?;
    if same {
        return Err(DENIED);
    }
    let (state, user, event) = if accept {
        (
            "approved",
            Some(approve(&mut a, &item).await?),
            "JOIN_APPROVED",
        )
    } else {
        ("rejected", None, "JOIN_REJECTED")
    };
    let changed=sqlx::query("UPDATE join_requests SET state=$2,user_id=$3,reviewed_by=$4,reviewer_role=$5,
        reason=$6,resolved_at=clock_timestamp(),version=version+1 WHERE id=$1 AND expires_at>clock_timestamp()")
        .bind(id).bind(state).bind(user).bind(actor).bind(json!(a.member.role).as_str().ok_or(INTERNAL)?)
        .bind(decision.reason).execute(&mut *a.tx).await?;
    if changed.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    audit(&mut a.tx, org, Some(actor), event, "join_request", id).await?;
    let result = json!({"id":id,"state":state,"version":decision.version+1,"reviewer_id":actor});
    retry.save(&mut a, &result).await?;
    a.tx.commit().await?;
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seats_from_rule() {
        assert_eq!(limit(DRAFT).ok(), Some(2));
        assert!(limit("no rule").is_err());
    }
}

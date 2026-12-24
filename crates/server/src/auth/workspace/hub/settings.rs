use super::*;

pub(in crate::auth::workspace) async fn prefs(a: &mut Actor) -> AuthResult<Value> {
    Ok(
        sqlx::query_scalar("SELECT settings FROM user_preferences WHERE user_id=$1")
            .bind(a.user())
            .fetch_optional(&mut *a.tx)
            .await?
            .unwrap_or_else(|| json!({"app":[],"mobile":[],"mascot":true,"local_ai":false})),
    )
}
pub(super) async fn profile(mut a: Actor) -> AuthResult {
    let mut v:Value=sqlx::query_scalar("SELECT jsonb_build_object('name',name,'email',email,'totp',totp_secret IS NOT NULL,
        'google_only', password_hash IS NULL OR EXISTS(SELECT FROM current_google_officers WHERE user_id=$1)) FROM users WHERE id=$1")
        .bind(a.user()).fetch_one(&mut *a.tx).await?;
    v["prefs"] = prefs(&mut a).await?;
    if chair(&a) && !a.member.archived {
        v["join_review"] = json!(
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM current_google_officers
            WHERE org_id=$1 AND term_id=$2 AND user_id=$3)"
            )
            .bind(a.org())
            .bind(a.term())
            .bind(a.user())
            .fetch_one(&mut *a.tx)
            .await?
        );
    }
    if !a.member.archived && (chair(&a) || a.member.can_manage_accounts()) {
        v["departments"]=json!(sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'name',name) FROM departments WHERE org_id=$1 AND term_id=$2 ORDER BY name").bind(a.org()).bind(a.term()).fetch_all(&mut *a.tx).await?);
    }
    if a.member.can_manage_accounts() {
        v["admin"]=sqlx::query_scalar("SELECT jsonb_build_object(
          'members',(SELECT jsonb_agg(jsonb_build_object('name',u.name,'role',m.role,'department',d.name) ORDER BY u.name)
            FROM memberships m JOIN users u ON u.id=m.user_id LEFT JOIN departments d ON d.id=m.department_id
            WHERE m.org_id=$1 AND m.term_id=$2 AND m.revoked_at IS NULL AND u.disabled_at IS NULL),
          'departments',(SELECT jsonb_agg(name ORDER BY name) FROM departments WHERE org_id=$1 AND term_id=$2),
          'terms',(SELECT jsonb_agg(jsonb_build_object('name',name,'from',starts_on,'to',ends_on) ORDER BY starts_on DESC) FROM terms WHERE org_id=$1),
          'accounts',(SELECT jsonb_agg(code||' · '||name ORDER BY code) FROM accounts WHERE org_id=$1))")
          .bind(a.org()).bind(a.term()).fetch_one(&mut *a.tx).await?;
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    app: Vec<String>,
    mobile: Vec<String>,
    quiet: Option<[u16; 2]>,
    mascot: bool,
    reduced: Option<bool>,
    local_ai: bool,
}
pub(super) async fn save(mut a: Actor, req: Request) -> AuthResult {
    let v = calendar::body(req).await?;
    let p: Preferences = serde_json::from_value(v.clone()).map_err(|_| INVALID)?;
    for muted in [&p.app, &p.mobile] {
        if muted.len() > 5
            || muted.iter().any(|k| {
                !matches!(
                    k.as_str(),
                    "result" | "mention" | "deadline" | "original" | "closing"
                )
            })
        {
            return Err(INVALID);
        }
    }
    if p.quiet
        .is_some_and(|[x, y]| x == y || x >= 1440 || y >= 1440)
    {
        return Err(INVALID);
    }
    let mut settings = json!({"app":p.app,"mobile":p.mobile,"quiet":p.quiet,"mascot":p.mascot,"local_ai":p.local_ai});
    if let Some(reduced) = p.reduced {
        settings["reduced"] = json!(reduced);
    }
    sqlx::query("INSERT INTO user_preferences(user_id,settings) VALUES($1,$2) ON CONFLICT(user_id) DO UPDATE SET settings=excluded.settings")
        .bind(a.user()).bind(&settings).execute(&mut *a.tx).await?;
    a.tx.commit().await?;
    Ok(Json(settings))
}

// Keep the existing metadata-only endpoint intact. Only non-sensitive state
// transitions are shown, never an arbitrary string, object or signed payload.
fn summary(v: &Value) -> Value {
    let mut result = json!({});
    for field in [
        "revision", "version", "number", "round", "done", "count", "deleted", "amount", "weight",
        "value", "approved", "active", "position",
    ] {
        if v[field].is_boolean() || v[field].is_number() {
            result[field] = v[field].clone();
        }
    }
    for field in ["status", "phase", "state"] {
        if let Some(s) = v[field].as_str()
            && matches!(
                s,
                "Draft"
                    | "InReview"
                    | "Approved"
                    | "Rejected"
                    | "Active"
                    | "Ended"
                    | "Submitted"
                    | "Confirmed"
                    | "Posted"
                    | "Scheduled"
                    | "Pending"
                    | "done"
                    | "live"
                    | "voting"
                    | "minutes"
            )
        {
            result[field] = json!(s);
        }
    }
    result
}
pub(super) async fn audit(mut a: Actor) -> AuthResult {
    if !a.member.can_read_audit() {
        return Err(DENIED);
    }
    let f = &a.filters;
    if f.before_seq.is_some_and(|v| v <= 0)
        || [&f.from, &f.to]
            .into_iter()
            .flatten()
            .any(|s| planned_date(s).is_none())
        || matches!((&f.from,&f.to),(Some(x),Some(y)) if x>y)
    {
        return Err(INVALID);
    }
    let mut rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('seq',l.seq,'name',u.name,'action',l.action,
        'type',l.target_type,'target',l.target_id,'at',to_char(l.created_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI:SS'),
        'before',l.before_state,'after',l.after_state)
        FROM audit_log l LEFT JOIN users u ON u.id=l.created_by
        WHERE l.org_id=$1 AND l.term_id=$2 AND ($3::bigint IS NULL OR l.seq<$3)
        AND ($4::text IS NULL OR (l.created_at AT TIME ZONE 'Asia/Seoul')::date>=$4::date)
        AND ($5::text IS NULL OR (l.created_at AT TIME ZONE 'Asia/Seoul')::date<=$5::date)
        AND ($6::text IS NULL OR strpos(lower(concat_ws(' ',u.name,l.action,l.target_type,l.target_id)),lower($6))>0)
        ORDER BY l.seq DESC LIMIT 101").bind(a.org()).bind(a.term()).bind(f.before_seq).bind(&f.from).bind(&f.to).bind(&f.q)
        .fetch_all(&mut *a.tx).await?;
    let next = if rows.len() > 100 {
        rows.pop();
        rows.last().map(|x| x["seq"].clone())
    } else {
        None
    };
    for row in &mut rows {
        for field in ["before", "after"] {
            row[field] = summary(&row[field]);
        }
    }
    Ok(Json(json!({"entries":rows,"next":next})))
}

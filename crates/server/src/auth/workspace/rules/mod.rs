//! Only a meeting agenda link can turn a motion into an edition.
use super::super::{CONFLICT, nonempty};
use super::*;
use core_types::rules::{DRAFT, LINKS, parse};
mod vote;

pub(super) use vote::{guard, settle, sweep};

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new().route(
        "/api/v1/rules",
        read(history).merge(axum::routing::post(change).layer(DefaultBodyLimit::max(128 * 1024))),
    )
}
fn seat(a: &Actor) -> AuthResult<&'static str> {
    if a.member.archived {
        return Err(DENIED);
    }
    match a.member.role {
        Role::President => Ok("PRESIDENT"),
        Role::VicePresident => Ok("VICE_PRESIDENT"),
        Role::DeptLead | Role::Treasurer => Ok("LEAD"),
        _ => Err(DENIED),
    }
}
pub(super) async fn current(a: &mut Actor) -> AuthResult<Value> {
    let mut v=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('edition',edition,'source',source,'hash',sha256,'settings',settings,
       'effective',to_char(effective_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'))
       FROM rule_versions WHERE org_id=$1 AND effective_at<=now() ORDER BY edition DESC LIMIT 1")
       .bind(a.org()).fetch_optional(&mut *a.tx).await?.unwrap_or_else(||json!({"edition":0}));
    v["write"] = json!(seat(a).is_ok());
    Ok(v)
}
pub(super) async fn settings(a: &mut Actor) -> AuthResult<Value> {
    Ok(sqlx::query_scalar::<_,Value>("SELECT settings FROM rule_versions WHERE org_id=$1 AND effective_at<=now() ORDER BY edition DESC LIMIT 1")
        .bind(a.org()).fetch_optional(&mut *a.tx).await?.unwrap_or(Value::Null))
}
async fn history(mut a: Actor) -> AuthResult {
    let role = seat(&a)?;
    let items: Vec<Value> = sqlx::query_scalar(include_str!("history.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(role)
        .fetch_all(&mut *a.tx)
        .await?;
    Ok(Json(
        json!({"items":items,"current":current(&mut a).await?}),
    ))
}
async fn change(mut a: Actor, req: Request) -> AuthResult {
    let role = seat(&a)?;
    let key = request_key(req.headers())?;
    let b = calendar::body(req).await?;
    let retry = approval::replay::Submission::with_tag(key, "Rules", "/api/v1/rules", &b)?;
    let room: Uuid =
        sqlx::query_scalar("SELECT id FROM rooms WHERE org_id=$1 AND term_id=$2 AND kind='plaza'")
            .bind(a.org())
            .bind(a.term())
            .fetch_optional(&mut *a.tx)
            .await?
            .ok_or(DENIED)?;
    if !matches!(a.grants.get(&room), Some(RoomAccess::Write)) {
        return Err(DENIED);
    }
    chat::lock(&mut a, room).await?;
    if let Some(r) = retry.previous(&mut a).await? {
        return Ok(Json(r));
    }
    approval::check_rule_change(&mut a).await?;
    let op = b["op"].as_str().ok_or(INVALID)?;
    let id = match op {
        "propose" => propose(&mut a, room, &b).await?,
        "sign" | "withdraw" => {
            let id = b["id"]
                .as_str()
                .ok_or(INVALID)?
                .parse::<Uuid>()
                .map_err(|_| INVALID)?;
            let (owner, status): (Uuid, String) = sqlx::query_as(
                "SELECT author,status FROM rule_state WHERE id=$1 AND org_id=$2 AND term_id=$3",
            )
            .bind(id)
            .bind(a.org())
            .bind(a.term())
            .fetch_optional(&mut *a.tx)
            .await?
            .ok_or(DENIED)?;
            if op == "withdraw" {
                if owner != a.user() {
                    return Err(DENIED);
                }
                if !matches!(status.as_str(), "sign" | "notice" | "ready") {
                    return Err(CONFLICT);
                }
                sqlx::query("INSERT INTO rule_results(motion,result) VALUES($1,'withdrawn')")
                    .bind(id)
                    .execute(&mut *a.tx)
                    .await?;
            } else if status != "sign" {
                return Err(CONFLICT);
            }
            id
        }
        _ => return Err(INVALID),
    };
    if op != "withdraw" {
        sponsor(&mut a, room, id, role).await?;
    }
    let result = json!({"id":id,"op":op});
    approval::audit(
        &mut a,
        &format!("RULE_{}", op.to_uppercase()),
        "rule",
        id,
        None,
        &result,
    )
    .await?;
    chat::signal(&mut a, room).await?;
    retry.save(&mut a, &result).await?;
    a.tx.commit().await?;
    Ok(Json(result))
}
async fn propose(a: &mut Actor, room: Uuid, b: &Value) -> AuthResult<Uuid> {
    let raw = b["text"].as_str().ok_or(INVALID)?;
    let reason = nonempty(b["reason"].as_str().ok_or(INVALID)?.trim(), 500)?;
    let key = b["article"].as_str().ok_or(INVALID)?;
    if reason.contains('\0') || raw.contains('\0') {
        return Err(INVALID);
    }
    let current = current(a).await?;
    if b["edition"] != current["edition"] || (key == "adopt") != (current["edition"] == 0) {
        return Err(CONFLICT);
    }
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM rule_state WHERE org_id=$1 AND article=$2
        AND ((term_id=$3 AND result IS NULL) OR status='scheduled'))",
    )
    .bind(a.org())
    .bind(key)
    .bind(a.term())
    .fetch_one(&mut *a.tx)
    .await?
    {
        return Err(CONFLICT);
    }
    let base = parse(current["source"].as_str().unwrap_or(DRAFT)).map_err(|_| INTERNAL)?;
    let source = if key == "adopt" {
        raw.to_string()
    } else {
        base.replace(key, raw).map_err(|_| INVALID)?
    };
    let new = parse(&source).map_err(|_| INVALID)?;
    if new.synced() != source {
        return Err(INVALID);
    }
    let (previous, proposed, title) = if key == "adopt" {
        ("", source.as_str(), "학생회 운영 규율 제정".to_string())
    } else {
        let new_item = new.find(key).ok_or(INVALID)?;
        (
            base.find(key).ok_or(INVALID)?.raw,
            new_item.raw,
            format!("{} 개정", new_item.title),
        )
    };
    let changes: Vec<_> = LINKS
        .iter()
        .filter(|l| base.settings[l.key] != new.settings[l.key])
        .map(|l| {
            format!(
                "{} · {} → {}{}",
                l.label, base.settings[l.key], new.settings[l.key], l.unit
            )
        })
        .collect();
    sqlx::query_scalar("INSERT INTO rule_motions(org_id,term_id,room_id,author,article,title,reason,previous,proposed,changes)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id")
        .bind(a.org()).bind(a.term()).bind(room).bind(a.user()).bind(key).bind(title).bind(reason).bind(previous).bind(proposed).bind(json!(changes))
        .fetch_one(&mut *a.tx).await.map_err(Into::into)
}
async fn sponsor(a: &mut Actor, room: Uuid, id: Uuid, role: &str) -> AuthResult<()> {
    let user = a.user();
    if sqlx::query(
        "INSERT INTO rule_sponsors(motion,author,seat) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(user)
    .bind(role)
    .execute(&mut *a.tx)
    .await?
    .rows_affected()
        != 1
    {
        return Err(CONFLICT);
    }
    let (key,title,reason,proposed,quorum):(String,String,String,String,bool)=sqlx::query_as(
        "SELECT article,title,reason,proposed,(SELECT count(DISTINCT s.seat) FILTER(WHERE s.seat<>'LEAD')=2 OR count(*) FILTER(WHERE s.seat='LEAD')>=4
          FROM rule_sponsors s JOIN current_memberships m ON m.term_id=p.term_id AND m.user_id=s.author
          WHERE s.motion=p.id AND (m.role::text=s.seat OR (s.seat='LEAD' AND m.role IN ('TREASURER','DEPT_LEAD'))))
          FROM rule_motions p WHERE p.id=$1").bind(id).fetch_one(&mut *a.tx).await?;
    let cfg = settings(a).await?;
    let days = if key == "adopt" {
        0
    } else if key.starts_with("bylaw-") {
        cfg["bylaw_days"].as_i64().ok_or(INTERNAL)?
    } else if quorum {
        cfg["charter_days"].as_i64().ok_or(INTERNAL)?
    } else {
        return Ok(());
    };
    let text = if days == 0 {
        format!("제정 표결 요청 · {title}\n{reason}\n규율 → 발의·이력에서 원문을 확인하세요.")
    } else {
        format!("규율 개정 공고 · {days}일 · {title}\n이유 · {reason}\n{proposed}")
    };
    sqlx::query("WITH msg AS (INSERT INTO messages(org_id,term_id,room_id,created_by) VALUES($1,$2,$3,$4) RETURNING *),
       body AS (INSERT INTO message_versions(org_id,term_id,message_id,version,body,request_key,created_by)
          SELECT org_id,term_id,id,1,$5,'rules-'||id,$4 FROM msg RETURNING message_id)
       INSERT INTO rule_notices(motion,published_at,ready_at,message_id)
          SELECT $6,created_at,created_at+make_interval(hours=>$7),id FROM msg")
       .bind(a.org()).bind(a.term()).bind(room).bind(user).bind(text).bind(id).bind((days*24) as i32).execute(&mut *a.tx).await?;
    Ok(())
}

use super::super::{CONFLICT, nonempty};
use super::*;
use time::OffsetDateTime;
mod reports;

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new().route(
        "/api/v1/council",
        read(list).merge(write(MethodFilter::POST, change)),
    )
}
fn office(a: &Actor) -> &'static str {
    match a.member.role {
        Role::President => "PRESIDENT",
        Role::VicePresident => "VICE_PRESIDENT",
        _ => "LEAD",
    }
}
fn allowed(a: &Actor) -> AuthResult<()> {
    if a.member.archived || matches!(a.member.role, Role::Admin | Role::Auditor) {
        return Err(DENIED);
    }
    Ok(())
}
fn field<'a>(v: &'a Value, k: &str, n: usize) -> AuthResult<&'a str> {
    let s = v[k].as_str().ok_or(INVALID)?.trim();
    nonempty(s, n)?;
    Ok(s)
}
fn uuid(b: &Value, k: &str) -> AuthResult<Uuid> {
    field(b, k, 36)?.parse().map_err(|_| INVALID)
}
fn writable(a: &Actor, id: Uuid) -> AuthResult<()> {
    if matches!(a.grants.get(&id), Some(RoomAccess::Write)) {
        Ok(())
    } else {
        Err(DENIED)
    }
}
async fn plaza(a: &mut Actor) -> AuthResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM rooms WHERE org_id=$1 AND term_id=$2 AND kind='plaza'")
        .bind(a.org())
        .bind(a.term())
        .fetch_optional(&mut *a.tx)
        .await?
        .ok_or(DENIED)
}
async fn list(mut a: Actor) -> AuthResult {
    allowed(&a)?;
    let room = plaza(&mut a).await?;
    let pairs = reports::pairs(&mut a).await?;
    let cases: Vec<Value> = sqlx::query_scalar(include_str!("list.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(a.rooms())
        .bind(office(&a))
        .fetch_all(&mut *a.tx)
        .await?;
    let write = a
        .grants
        .iter()
        .filter_map(|(id, g)| matches!(g, RoomAccess::Write).then_some(*id))
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"plaza":room,"write":write,"lead":office(&a)=="LEAD","department":a.member.department_id,
        "user":a.user(),"pairs":pairs,"items":cases,"settings":rules::settings(&mut a).await?}),
    ))
}
async fn change(mut a: Actor, req: Request) -> AuthResult {
    allowed(&a)?;
    let key = request_key(req.headers())?;
    let b = calendar::body(req).await?;
    let retry = approval::replay::Submission::with_tag(key, "Council", "/api/v1/council", &b)?;
    let op = field(&b, "op", 20)?;
    let public = plaza(&mut a).await?;
    let room = if b.get("room").is_some() {
        uuid(&b, "room")?
    } else {
        public
    };
    writable(&a, room)?;
    // Use the room's existing lock for message versions, petitions and meeting agendas.
    chat::lock(&mut a, room).await?;
    if let Some(result) = retry.previous(&mut a).await? {
        return Ok(Json(result));
    }
    let id = match op {
        "decision" => decision(&mut a, room, &b).await?,
        "joint" | "special" | "emergency" if room == public => create(&mut a, room, op, &b).await?,
        "report" if room == public => reports::schedule(&mut a, room, &b).await?,
        "comment" | "options" | "result" | "confirm" | "agree" | "ballot" | "request"
        | "correct" => {
            let id = uuid(&b, "id")?;
            let c: Case = sqlx::query_as(
                "SELECT id,kind,author,facilitator,office,agreed IS NOT NULL agreed,
                (due_at<=clock_timestamp() OR coalesce(phase IN ('draft','review','done'),false)) expired,
                requests,meeting_id,choices IS NOT NULL ready
                FROM council_state WHERE id=$1 AND org_id=$2 AND term_id=$3 AND room_id=$4",
            )
            .bind(id)
            .bind(a.org())
            .bind(a.term())
            .bind(room)
            .fetch_optional(&mut *a.tx)
            .await?
            .ok_or(DENIED)?;
            action(&mut a, &c, op, &b).await?;
            id
        }
        _ => return Err(INVALID),
    };
    let result = json!({"id":id,"room":room,"op":op});
    approval::audit(
        &mut a,
        &format!("COUNCIL_{}", op.to_ascii_uppercase()),
        "council",
        id,
        None,
        &result,
    )
    .await?;
    if op != "emergency" {
        chat::signal(&mut a, room).await?;
    }
    retry.save(&mut a, &result).await?;
    a.tx.commit().await?;
    Ok(Json(result))
}

async fn decision(a: &mut Actor, room: Uuid, b: &Value) -> AuthResult<Uuid> {
    let title = field(b, "title", 120)?;
    let (body, source, version) = if b.get("source").is_some() {
        let id = uuid(b, "source")?;
        let (v,body,gone):(i32,String,bool)=sqlx::query_as("SELECT v.version,v.body,v.deleted FROM messages m JOIN message_versions v ON v.message_id=m.id
          WHERE m.id=$1 AND m.room_id=$2 AND m.term_id=$3 AND m.org_id=$4 AND m.meeting_event IS NULL ORDER BY v.version DESC LIMIT 1")
          .bind(id).bind(room).bind(a.term()).bind(a.org()).fetch_optional(&mut *a.tx).await?.ok_or(DENIED)?;
        if gone || b["version"] != v || body.trim().is_empty() {
            return Err(CONFLICT);
        }
        (body, Some(id), Some(v))
    } else {
        (field(b, "body", 4000)?.to_string(), None, None)
    };
    sqlx::query_scalar("INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,source_id,source_version)
      VALUES($1,$2,$3,'decision',$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING RETURNING id")
      .bind(a.org()).bind(a.term()).bind(room).bind(title).bind(body).bind(a.user()).bind(source).bind(version)
      .fetch_optional(&mut *a.tx).await?.ok_or(CONFLICT)
}
async fn create(a: &mut Actor, room: Uuid, kind: &str, b: &Value) -> AuthResult<Uuid> {
    let title = field(b, "title", 100)?;
    let cfg = rules::settings(a).await?;
    let limit = cfg["urgent_won"].as_i64().unwrap_or(100000);
    let body = field(b, "body", 2000)?;
    let mut amount = None;
    let mut role = None;
    let mut manager: Option<Uuid> = None;
    match kind {
        "emergency" => {
            if office(a) == "LEAD" {
                return Err(DENIED);
            }
            if b["category"] != "operations" || b["eligible"] != true {
                return Err(INVALID);
            }
            amount = Some(
                b["amount"]
                    .as_i64()
                    .filter(|v| (0..=limit).contains(v))
                    .ok_or(INVALID)? as i32,
            );
            role = Some(office(a));
        }
        "special" if office(a) != "LEAD" => return Err(DENIED),
        "joint" => {
            manager=Some(sqlx::query_scalar("SELECT m.user_id FROM current_memberships m JOIN users u ON u.id=m.user_id
               LEFT JOIN council_cases c ON c.term_id=m.term_id AND c.facilitator=m.user_id
               WHERE m.term_id=$1 AND m.org_id=$2 AND m.role NOT IN ('ADMIN','AUDITOR')
               GROUP BY m.user_id,u.name ORDER BY max(c.created_at) NULLS FIRST,u.name,m.user_id LIMIT 1")
               .bind(a.term()).bind(a.org()).fetch_one(&mut *a.tx).await?);
        }
        _ => {}
    }
    let id=sqlx::query_scalar("INSERT INTO council_cases(org_id,term_id,room_id,kind,title,body,author,facilitator,amount,office,opinion_hours,urgent_won)
      VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id")
      .bind(a.org()).bind(a.term()).bind(room).bind(kind).bind(title).bind(body).bind(a.user()).bind(manager).bind(amount).bind(role)
      .bind(cfg["opinion_hours"].as_i64().unwrap_or(48) as i32).bind(limit as i32)
      .fetch_one(&mut *a.tx).await?;
    if kind == "special" {
        append(a, id, "request", Value::Null).await?;
    }
    Ok(id)
}

#[derive(FromRow)]
struct Case {
    id: Uuid,
    kind: String,
    author: Uuid,
    facilitator: Option<Uuid>,
    office: Option<String>,
    agreed: bool,
    expired: Option<bool>,
    requests: i64,
    meeting_id: Option<Uuid>,
    ready: bool,
}
async fn append(a: &mut Actor, id: Uuid, op: &str, payload: Value) -> AuthResult<()> {
    let saved=sqlx::query("INSERT INTO council_actions(item,kind,author,payload) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(id).bind(op).bind(a.user()).bind(payload).execute(&mut *a.tx).await?;
    if saved.rows_affected() != 1 {
        return Err(CONFLICT);
    }
    Ok(())
}
async fn action(a: &mut Actor, c: &Case, op: &str, b: &Value) -> AuthResult<()> {
    let user = a.user();
    let value = match (c.kind.as_str(), op) {
        ("decision", "correct") if user == c.author || office(a) != "LEAD" => {
            if c.requests > 0 {
                return Err(CONFLICT);
            }
            json!(field(b, "text", 4000)?)
        }
        ("decision" | "special" | "emergency", "request") => {
            if office(a) != "LEAD" || (c.kind == "emergency" && !c.agreed) {
                return Err(DENIED);
            }
            if c.requests >= 4 || c.meeting_id.is_some() {
                return Err(CONFLICT);
            }
            Value::Null
        }
        ("emergency", "agree") => {
            if office(a) == "LEAD" || c.author == user || c.office.as_deref() == Some(office(a)) {
                return Err(DENIED);
            }
            if b["eligible"] != true {
                return Err(INVALID);
            }
            let current:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM current_memberships WHERE term_id=$1 AND user_id=$2 AND role=$3)")
                .bind(a.term()).bind(c.author).bind(&c.office).fetch_one(&mut *a.tx).await?;
            if !current {
                return Err(CONFLICT);
            }
            Value::Null
        }
        ("emergency", "ballot") => {
            if !c.agreed || c.expired != Some(false) {
                return Err(CONFLICT);
            }
            json!(b["yes"].as_bool().ok_or(INVALID)?)
        }
        ("joint", "comment") => {
            if c.expired != Some(false) {
                return Err(CONFLICT);
            }
            let s = field(b, "text", 1000)?;
            if s.split_whitespace().collect::<String>() == "의견없음" {
                return Err(INVALID);
            }
            json!(s)
        }
        ("joint", "options") => {
            if c.facilitator != Some(user) {
                return Err(DENIED);
            }
            if c.expired != Some(true) || c.ready {
                return Err(CONFLICT);
            }
            let values = meeting::strings(&b["options"], 2, 8)?;
            json!(values)
        }
        ("report", "result" | "confirm") => return reports::finish(a, c.id, op, b).await,
        _ => return Err(DENIED),
    };
    append(a, c.id, op, value).await?;
    if op == "agree" {
        sqlx::query("WITH msg AS (INSERT INTO messages(org_id,term_id,room_id,created_by)
          SELECT org_id,term_id,room_id,$1 FROM council_cases WHERE id=$2 RETURNING *)
          INSERT INTO message_versions(org_id,term_id,message_id,version,body,request_key,created_by)
          SELECT m.org_id,m.term_id,m.id,1,format('긴급 조치 공지 · %s / %s / 비용 %s원 · 72시간 안에 결정 탭에서 표결',c.title,c.body,c.amount),
          'urgent-'||m.id,$1 FROM msg m,council_cases c WHERE c.id=$2")
          .bind(user).bind(c.id).execute(&mut *a.tx).await?;
    }
    Ok(())
}

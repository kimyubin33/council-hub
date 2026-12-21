//! Meetings share the chat's per-room transaction lock. A post can never
//! straddle two agenda items, or land in the room after the meeting ends.
use super::super::{CONFLICT, nonempty};
use super::*;
use axum::extract::FromRequest;
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use std::collections::HashSet;
mod minutes;
mod queue;
mod regular;
mod votes;
pub use minutes::sweep_minutes;

const QUORUM: usize = 7;

pub(super) fn routes() -> Router<Option<Auth>> {
    let mut routes = Router::new()
        .route(
            "/api/v1/rooms/{room_id}/meetings",
            read(list).merge(write(MethodFilter::POST, command)),
        )
        .route("/api/v1/meetings/{meeting_id}", read(list));
    for path in [
        "join",
        "presence",
        "start",
        "cancel",
        "agenda/next",
        "votes",
        "collect",
        "opinions",
        "end",
        "minutes",
        "confirm",
    ] {
        routes = routes.route(
            &format!("/api/v1/meetings/{{meeting_id}}/{path}"),
            write(MethodFilter::POST, command),
        );
    }
    for path in ["ballots", "close", "decide"] {
        routes = routes.route(
            &format!("/api/v1/votes/{{vote_id}}/{path}"),
            write(MethodFilter::POST, command),
        );
    }
    routes
}

#[derive(FromRow, Serialize)]
struct Meeting {
    id: Uuid,
    org_id: Uuid,
    term_id: Uuid,
    room_id: Uuid,
    host: Uuid,
    title: String,
    agenda: Vec<String>,
    position: i32,
    phase: String,
    revision: i32,
    record_id: Option<Uuid>,
    started: Option<String>,
    ended: Option<String>,
    post_by: Option<String>,
    confirm_by: Option<String>,
    late: bool,
    regular_on: Option<String>,
    briefing: Vec<String>,
}
async fn get(db: &mut PgConnection, room: Uuid, id: Uuid) -> AuthResult<Meeting> {
    sqlx::query_as("SELECT id,org_id,term_id,room_id,host,title,agenda,position,phase,revision,record_id,
        to_char(started_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI') started,
        to_char(ended_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI') ended,
        to_char((ended_at+interval '48 hours') AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI') post_by,
        to_char((posted_at+interval '72 hours') AT TIME ZONE 'Asia/Seoul','MM-DD HH24:MI') confirm_by,
        created_at>clock_timestamp()-interval '24 hours' AND (regular_on IS NULL OR cardinality(agenda)>5) AS late,
        regular_on::text,briefing
        FROM meetings WHERE room_id=$1 AND id=$2")
        .bind(room).bind(id).fetch_optional(db).await?.ok_or(MISSING)
}

#[derive(FromRow, Serialize)]
struct Seat {
    id: Uuid,
    name: String,
    attended: bool,
    confirmed: bool,
    deemed: bool,
    consent: bool,
    online: bool,
}
async fn seats(db: &mut PgConnection, id: Uuid) -> AuthResult<Vec<Seat>> {
    Ok(sqlx::query_as("SELECT p.user_id id,p.name,p.attended,p.confirmed_at IS NOT NULL confirmed,p.deemed,p.consent,
       EXISTS(SELECT FROM sessions s JOIN current_memberships c ON c.user_id=s.user_id AND c.org_id=s.org_id
       JOIN rooms r ON r.term_id=c.term_id AND r.org_id=c.org_id
       WHERE s.id=p.session_id AND s.user_id=p.user_id AND p.seen_at>clock_timestamp()-interval '90 seconds'
       AND s.revoked_at IS NULL AND r.id=m.room_id
       AND (c.role IN ('PRESIDENT','VICE_PRESIDENT') OR
            (c.role IN ('DEPT_LEAD','TREASURER') AND
            (r.kind='plaza' OR r.department_id=c.department_id OR
            (r.kind='executive' AND c.role='TREASURER') OR
            (r.kind='project' AND EXISTS(SELECT FROM room_members rm WHERE rm.room_id=r.id AND rm.membership_id=c.id
            AND rm.joined_at<=now() AND (rm.left_at IS NULL OR rm.left_at>now())))))) ) online
       FROM meeting_members p JOIN meetings m ON m.id=p.meeting_id WHERE p.meeting_id=$1 ORDER BY p.name,p.user_id")
    .bind(id).fetch_all(db).await?)
}

// AI receives only a draft-stage meeting's agenda and aggregate outcomes.
// Neither individual choices nor the secret ballot participation list is used.
pub(super) async fn draft_source(
    a: &mut Actor,
    id: Uuid,
    revision: i32,
) -> AuthResult<(Vec<String>, Vec<(Uuid, String)>, Vec<Value>)> {
    let room = a.require_room(true)?;
    chat::lock(a, room).await?;
    let m = get(&mut a.tx, room, id).await?;
    if m.org_id != a.org() || m.term_id != a.term() || m.host != a.user() {
        return Err(DENIED);
    }
    if m.phase != "draft" || m.revision != revision {
        return Err(CONFLICT);
    }
    let people = seats(&mut a.tx, id)
        .await?
        .into_iter()
        .filter(|p| p.attended)
        .map(|p| (p.id, p.name))
        .collect::<Vec<_>>();
    if !people.iter().any(|p| p.0 == a.user()) {
        return Err(DENIED);
    }
    let results = votes::summaries(&mut a.tx, id, people.len()).await?;
    Ok((m.agenda, people, results))
}

async fn list(mut a: Actor) -> AuthResult {
    let room = a.require_room(false)?;
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
        .bind(format!("chat/{room}"))
        .execute(&mut *a.tx)
        .await?;
    let recent: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title,'phase',phase)
        FROM meetings WHERE room_id=$1 AND phase<>'cancelled'
        ORDER BY (phase IN ('lobby','live')) DESC,(phase<>'done') DESC,created_at DESC LIMIT 50",
    )
    .bind(room)
    .fetch_all(&mut *a.tx)
    .await?;
    let current = a
        .target
        .meeting_id
        .map(Uuid::from)
        .or_else(|| recent.first()?.get("id")?.as_str()?.parse().ok());
    let can_call = a.require_room(true).is_ok()
        && matches!(a.member.role, Role::President | Role::VicePresident);
    let choices = if can_call {
        chat::members(&mut a, room, true).await?
    } else {
        vec![]
    };
    let mut result = json!({"room_id":room,"recent":recent,"can_call":can_call,"choices":choices,"meeting":null});
    if can_call {
        result["regular_on"] = json!(regular::slot(&mut a, room).await?);
        result["pending"] = json!(
            queue::pending(&mut a, room)
                .await?
                .into_iter()
                .map(|t| t.title)
                .collect::<Vec<_>>()
        );
    }
    if let Some(id) = current {
        let m = get(&mut a.tx, room, id).await?;
        let members = seats(&mut a.tx, id).await?;
        let me = members.iter().find(|p| p.id == a.user());
        let staff = me.is_some_and(|p| p.attended);
        let writable = a.require_room(true).is_ok();
        let mut data = json!(m);
        data["members"] = json!(members);
        data["joined"] = json!(me.is_some_and(|p| p.online));
        data["invited"] = json!(me.is_some() && writable);
        data["host"] = json!(a.user() == m.host && writable);
        data["president"] = json!(a.member.role == Role::President && writable);
        data["attending"] = json!(staff && writable);
        data["confirmed"] = json!(me.is_some_and(|p| p.confirmed));
        data["polls"] = json!(votes::visible(&mut a, id, &members).await?);
        regular::enrich(&mut a, &m, &members, &mut data).await?;
        if m.phase == "live" {
            data["linked"] = json!(queue::current(&mut a.tx, &m).await?);
        }
        if (m.phase == "review" && staff) || m.phase == "done" {
            data["minutes"] = minutes::latest(&mut a.tx, id, m.revision).await?;
        }
        if m.phase == "done" {
            let tasks:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',t.id,'title',t.title,'name',p.name,'due',t.due_on,'backup',t.backup_id,'weight',t.weight)
                FROM meeting_tasks t JOIN meeting_members p ON p.meeting_id=t.meeting_id AND p.user_id=t.owner_id
                WHERE t.meeting_id=$1 ORDER BY ordinal").bind(id).fetch_all(&mut *a.tx).await?;
            data["registered_tasks"] = json!(tasks);
        }
        result["meeting"] = data;
    }
    Ok(Json(result))
}

async fn command(mut a: Actor, req: Request) -> AuthResult {
    let room = a.require_room(true)?;
    let path = req.uri().path().to_owned();
    let op = path.rsplit('/').next().ok_or(INVALID)?;
    let key = request_key(req.headers())?;
    let Json(body) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        Json::<Value>::from_request(req, &()),
    )
    .await
    .map_err(|_| INVALID)?
    .map_err(|_| INVALID)?;
    if !body.is_object() {
        return Err(INVALID);
    }
    // Never retain even a digest of a low-cardinality secret ballot.
    let replay = if matches!(op, "ballots" | "presence") {
        None
    } else {
        Some(approval::replay::Submission::with_tag(
            key, "Meeting", &path, &body,
        )?)
    };
    chat::lock(&mut a, room).await?;
    if let Some(r) = &replay
        && let Some(saved) = r.previous(&mut a).await?
    {
        return Ok(Json(saved));
    }
    let id = if let Some(id) = a.target.meeting_id.map(Uuid::from) {
        let m = get(&mut a.tx, room, id).await?;
        let people = seats(&mut a.tx, id).await?;
        act(&mut a, &m, &people, op, &body).await?;
        id
    } else {
        create(&mut a, room, &body).await?
    };
    let receipt = json!({"room_id":room,"id":id,"operation":op});
    if op != "presence" {
        let target = a.target.vote_id.map(Uuid::from);
        approval::audit(
            &mut a,
            &format!("MEETING_{}", op.to_ascii_uppercase()),
            if target.is_some() { "vote" } else { "meeting" },
            target.unwrap_or(id),
            None,
            &receipt,
        )
        .await?;
        chat::signal(&mut a, room).await?;
    }
    if let Some(r) = replay {
        r.save(&mut a, &receipt).await?;
    }
    a.tx.commit().await?;
    Ok(Json(receipt))
}

pub(super) fn strings(v: &Value, min: usize, max: usize) -> AuthResult<Vec<String>> {
    let items = v.as_array().ok_or(INVALID)?;
    if !(min..=max).contains(&items.len()) {
        return Err(INVALID);
    }
    let values = items
        .iter()
        .map(|s| nonempty(s.as_str().ok_or(INVALID)?, 120).map(str::to_owned))
        .collect::<AuthResult<Vec<_>>>()?;
    if values.iter().any(|s| s.contains(['\n', '\r']))
        || values.iter().collect::<HashSet<_>>().len() != items.len()
    {
        return Err(INVALID);
    }
    Ok(values)
}

async fn create(a: &mut Actor, room: Uuid, body: &Value) -> AuthResult<Uuid> {
    if !matches!(a.member.role, Role::President | Role::VicePresident) {
        return Err(DENIED);
    }
    let title = nonempty(body["title"].as_str().ok_or(INVALID)?, 120)?;
    let regular = match body.get("regular_on") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let requested = v.as_str().ok_or(INVALID)?;
            if regular::slot(a, room).await?.as_deref() != Some(requested) {
                return Err(CONFLICT);
            }
            Some(requested)
        }
    };
    let (agenda, briefing, links) = queue::plan(a, room, regular.is_some(), body).await?;
    let invited: Vec<Uuid> =
        serde_json::from_value(body["invited"].clone()).map_err(|_| INVALID)?;
    let people = chat::members(a, room, true).await?;
    if invited.len() < QUORUM
        || ((regular.is_some() || !links.is_empty()) && invited.len() != people.len())
        || !invited.contains(&a.user())
        || invited.iter().collect::<HashSet<_>>().len() != invited.len()
        || invited.iter().any(|id| !people.iter().any(|p| p.id == *id))
    {
        return Err(INVALID);
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO meetings(org_id,term_id,room_id,host,title,agenda,regular_on,briefing)
        VALUES($1,$2,$3,$4,$5,$6,$7::text::date,$8) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(room)
    .bind(a.user())
    .bind(title)
    .bind(agenda)
    .bind(regular)
    .bind(briefing)
    .fetch_optional(&mut *a.tx)
    .await?
    .ok_or(CONFLICT)?;
    for (position, item, rule) in links {
        sqlx::query(if rule {
            "INSERT INTO rule_agenda(meeting_id,position,motion) VALUES($1,$2,$3)"
        } else {
            "INSERT INTO council_agenda(meeting_id,position,item) VALUES($1,$2,$3)"
        })
        .bind(id)
        .bind(position)
        .bind(item)
        .execute(&mut *a.tx)
        .await?;
    }
    for p in people.into_iter().filter(|p| invited.contains(&p.id)) {
        sqlx::query("INSERT INTO meeting_members(meeting_id,user_id,name) VALUES($1,$2,$3)")
            .bind(id)
            .bind(p.id)
            .bind(p.name)
            .execute(&mut *a.tx)
            .await?;
    }
    check_in(a, id, true).await?;
    Ok(id)
}

async fn check_in(a: &mut Actor, id: Uuid, consent: bool) -> AuthResult<()> {
    sqlx::query(
        "UPDATE meeting_members SET seen_at=clock_timestamp(),session_id=$3,consent=consent OR $4
        WHERE meeting_id=$1 AND user_id=$2",
    )
    .bind(id)
    .bind(a.user())
    .bind(a.session_id)
    .bind(consent)
    .execute(&mut *a.tx)
    .await?;
    Ok(())
}

async fn act(a: &mut Actor, m: &Meeting, people: &[Seat], op: &str, b: &Value) -> AuthResult<()> {
    let user = a.user();
    let me = people.iter().find(|p| p.id == user).ok_or(DENIED)?;
    if matches!(op, "join" | "presence") {
        if m.phase != "lobby" && !(m.phase == "live" && me.attended) {
            return Err(CONFLICT);
        }
        if op == "presence" && !me.online {
            return Err(CONFLICT);
        }
        return check_in(a, m.id, op == "join" && b["consent"] == true).await;
    }
    if m.phase == "live" && !me.attended {
        return Err(DENIED);
    }
    let host = m.host == user;
    if !host && !matches!(op, "ballots" | "confirm" | "decide" | "opinions") {
        return Err(DENIED);
    }
    if !matches!(op, "ballots" | "close" | "decide") && b["revision"] != m.revision {
        return Err(CONFLICT);
    }
    let online = people
        .iter()
        .filter(|p| p.online && (m.phase == "lobby" || p.attended))
        .collect::<Vec<_>>();
    if matches!(op, "start" | "votes" | "ballots" | "decide")
        && (!me.online || online.len() < QUORUM)
    {
        return Err(CONFLICT);
    }
    match (m.phase.as_str(), op) {
        ("live", "collect" | "opinions") if me.online => regular::collect(a, m, op, b).await?,
        ("lobby", "cancel") => {
            sqlx::query("UPDATE meetings SET phase='cancelled',revision=revision+1 WHERE id=$1")
                .bind(m.id)
                .execute(&mut *a.tx)
                .await?;
        }
        ("lobby", "start") => {
            if m.late && online.iter().filter(|p| p.consent).count() * 2 <= online.len() {
                return Err(CONFLICT);
            }
            let ids = online.iter().map(|p| p.id).collect::<Vec<_>>();
            regular::prepare(a, m, &ids).await?;
            sqlx::query(
                "UPDATE meeting_members p SET attended=true,seat_role=c.role FROM current_memberships c
                 WHERE p.meeting_id=$1 AND p.user_id=ANY($2) AND c.user_id=p.user_id AND c.term_id=$3",
            )
            .bind(m.id)
            .bind(ids)
            .bind(m.term_id)
            .execute(&mut *a.tx)
            .await?;
            sqlx::query("UPDATE meetings SET phase='live',revision=revision+1,started_at=clock_timestamp() WHERE id=$1")
                .bind(m.id).execute(&mut *a.tx).await?;
            agenda_event(a, m, 1).await?;
        }
        ("live", "next" | "end") => {
            votes::ready(&mut a.tx, m, people).await?;
            queue::check(&mut a.tx, m, None).await?;
            rules::settle(a, m.id, m.position).await?;
            if op == "next" {
                if m.position as usize >= m.agenda.len() {
                    return Err(CONFLICT);
                }
                sqlx::query(
                    "UPDATE meetings SET position=position+1,revision=revision+1 WHERE id=$1",
                )
                .bind(m.id)
                .execute(&mut *a.tx)
                .await?;
                agenda_event(a, m, m.position + 1).await?;
            } else {
                if (m.regular_on.is_some() && m.position < 5)
                    || (m.position as usize) < m.briefing.len()
                {
                    return Err(CONFLICT);
                }
                sqlx::query("UPDATE meetings SET phase='draft',revision=revision+1,ended_at=clock_timestamp() WHERE id=$1")
                    .bind(m.id).execute(&mut *a.tx).await?;
                event(
                    a,
                    m,
                    m.position,
                    "end",
                    None,
                    &format!("회의 종료 · {}", m.title),
                )
                .await?;
            }
        }
        ("live", "votes" | "ballots" | "close" | "decide") => {
            rules::guard(a, m.id, m.position).await?;
            votes::act(a, m, people, op, b).await?;
            if op == "close" {
                rules::settle(a, m.id, m.position).await?;
            }
        }
        ("draft" | "review", "minutes") => minutes::post(a, m, people, b).await?,
        ("review", "confirm") if me.attended => minutes::confirm(a, m).await?,
        _ => return Err(CONFLICT),
    }
    Ok(())
}

async fn agenda_event(a: &mut Actor, m: &Meeting, n: i32) -> AuthResult<()> {
    let title = &m.agenda[(n - 1) as usize];
    event(
        a,
        m,
        n,
        "agenda",
        None,
        &format!("안건 {n}/{} · {title}", m.agenda.len()),
    )
    .await
}

async fn event(
    a: &mut Actor,
    m: &Meeting,
    n: i32,
    kind: &str,
    vote: Option<Uuid>,
    body: &str,
) -> AuthResult<()> {
    sqlx::query("WITH msg AS (
        INSERT INTO messages(org_id,term_id,room_id,created_by,meeting_id,agenda_number,meeting_event,vote_id,created_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp()) RETURNING id)
        INSERT INTO message_versions(org_id,term_id,message_id,version,body,request_key,created_by)
        SELECT $1,$2,id,1,$9,'meeting-'||id,$4 FROM msg")
        .bind(a.org()).bind(a.term()).bind(m.room_id).bind(a.user()).bind(m.id).bind(n).bind(kind).bind(vote).bind(body)
        .execute(&mut *a.tx).await?;
    Ok(())
}

pub(super) async fn chat_context(
    a: &mut Actor,
    room: Uuid,
) -> AuthResult<(Option<Uuid>, Option<i32>)> {
    let row:Option<(Uuid,i32,bool)>=sqlx::query_as("SELECT m.id,m.position,EXISTS(SELECT FROM meeting_members p
        WHERE p.meeting_id=m.id AND p.user_id=$2 AND p.attended) FROM meetings m WHERE m.room_id=$1 AND m.phase='live'")
        .bind(room).bind(a.user()).fetch_optional(&mut *a.tx).await?;
    match row {
        Some((id, n, true)) => {
            let user = a.user();
            if matches!(a.member.role, Role::President | Role::VicePresident)
                && regular::opinions(&mut a.tx, id, n, user)
                    .await?
                    .is_some_and(|s| s["released"] != true)
            {
                return Err(CONFLICT);
            }
            Ok((Some(id), Some(n)))
        }
        Some(_) => Err(DENIED),
        None => Ok((None, None)),
    }
}

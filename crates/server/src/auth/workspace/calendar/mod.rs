//! Room calendars and private events share the same term and membership checks.
use super::super::{CONFLICT, crypto, nonempty};
use super::*;
use axum::{extract::FromRequest, http::Method};
use serde::Serialize;
use std::collections::HashSet;
use time::{Date, Duration, OffsetDateTime};
mod ics;
const DAY: i64 = 86400;
const KST: i64 = 32400;
pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .route(
            "/api/v1/events",
            read(list).merge(write(MethodFilter::POST, change)),
        )
        .route(
            "/api/v1/events/{event_id}",
            write(MethodFilter::PATCH.or(MethodFilter::DELETE), change),
        )
        .route(
            "/api/v1/event-reminders",
            read(reminders).merge(write(MethodFilter::POST, ack)),
        )
        .route(
            "/api/v1/calendar/subscription",
            axum::routing::post(ics::issue).delete(ics::revoke),
        )
        .route("/api/v1/calendar/export", read(ics::download))
        .route("/api/v1/calendar.ics", get(ics::feed))
}
fn allowed(a: &Actor) -> AuthResult<()> {
    if a.member.archived || matches!(a.member.role, Role::Auditor | Role::Admin) {
        Err(DENIED)
    } else {
        Ok(())
    }
}
fn leader(a: &Actor) -> bool {
    matches!(a.member.role, Role::President | Role::VicePresident)
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Details {
    title: String,
    #[serde(default)]
    meeting: bool,
    start: i64,
    end: i64,
    all_day: bool,
    #[serde(default)]
    location: String,
    #[serde(default)]
    description: String,
    repeat: String,
    reminder: Option<i64>,
    #[serde(default)]
    attendees: Vec<Uuid>,
    record_id: Option<Uuid>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    room_id: Option<Uuid>,
    revision: Option<i32>,
    details: Details,
}
#[derive(FromRow, Serialize)]
struct Event {
    id: Uuid,
    created_by: Uuid,
    author: String,
    room_id: Option<Uuid>,
    revision: i32,
    #[sqlx(json)]
    details: Details,
    changed: i64,
}
impl Event {
    fn editable(&self, a: &Actor) -> bool {
        self.created_by == a.user() || (self.room_id.is_some() && leader(a))
    }
}
fn local(t: i64) -> AuthResult<Date> {
    Ok(
        OffsetDateTime::from_unix_timestamp(t.checked_add(KST).ok_or(INVALID)?)
            .map_err(|_| INVALID)?
            .date(),
    )
}
fn midnight(day: Date) -> i64 {
    day.midnight().assume_utc().unix_timestamp() - KST
}
impl Details {
    fn validate(&self) -> AuthResult<()> {
        nonempty(&self.title, 140)?;
        if self.title.contains(['\n', '\r'])
            || self.location.chars().count() > 180
            || self.description.chars().count() > 3000
            || self.start < -KST
            || self.end > 253370732400
            || self.end <= self.start
            || self.end - self.start > 366 * DAY
            || self.start % 60 != 0
            || self.end % 60 != 0
            || (self.all_day && ((self.start + KST) % DAY != 0 || (self.end + KST) % DAY != 0))
            || !matches!(
                self.repeat.as_str(),
                "none" | "weekly" | "biweekly" | "monthly"
            )
            || !matches!(self.reminder, None | Some(10 | 60 | 1440))
            || self.attendees.iter().collect::<HashSet<_>>().len() != self.attendees.len()
            || [&self.title, &self.location, &self.description]
                .iter()
                .any(|s| s.contains('\0'))
        {
            return Err(INVALID);
        }
        Ok(())
    }
    // Only scan dates overlapping this window, even for series started years ago.
    fn starts(&self, from: i64, to: i64) -> AuthResult<Vec<i64>> {
        if self.repeat == "none" {
            return Ok(if self.start < to && self.end > from {
                vec![self.start]
            } else {
                vec![]
            });
        }
        let first = local(self.start)?;
        let mut t = self.start + ((from - self.end).div_euclid(DAY) + 1).max(0) * DAY;
        let mut dates = vec![];
        while t < to {
            let n = (t - self.start) / DAY;
            if match self.repeat.as_str() {
                "weekly" => n % 7 == 0,
                "biweekly" => n % 14 == 0,
                "monthly" => local(t)?.day() == first.day(),
                _ => false,
            } {
                dates.push(t)
            }
            t += DAY;
        }
        Ok(dates)
    }
}
async fn events(a: &mut Actor) -> AuthResult<Vec<Event>> {
    allowed(a)?;
    Ok(sqlx::query_as(
        "SELECT e.id,e.created_by,u.name author,e.room_id,e.revision,e.details,
    floor(extract(epoch FROM e.updated_at))::bigint changed
    FROM events e JOIN users u ON u.id=e.created_by
    WHERE e.org_id=$1 AND e.term_id=$2 AND NOT e.deleted
    AND ((e.room_id IS NULL AND e.created_by=$3) OR e.room_id=ANY($4)) ORDER BY e.id",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(a.user())
    .bind(a.rooms())
    .fetch_all(&mut *a.tx)
    .await?)
}
async fn deadlines(a: &mut Actor) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar(include_str!("deadlines.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(leader(a) || a.member.role == Role::Treasurer)
        .fetch_all(&mut *a.tx)
        .await?)
}
async fn council(a: &mut Actor, from: i64, to: i64) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar(include_str!("council.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(from)
        .bind(to)
        .fetch_all(&mut *a.tx)
        .await?)
}
pub(super) async fn week(a: &mut Actor, from: i64) -> AuthResult<Vec<Value>> {
    let mut rows = Vec::new();
    for e in events(a).await? {
        for t in e.details.starts(from, from + 7 * DAY)? {
            rows.push(
                json!({"id":e.id,"start":t,"title":e.details.title,"all_day":e.details.all_day}),
            );
        }
    }
    rows.extend(council(a, from, from + 7 * DAY).await?);
    rows.sort_by_key(|e| e["start"].as_i64());
    Ok(rows)
}
async fn list(mut a: Actor) -> AuthResult {
    let month = a.filters.month.as_deref().ok_or(INVALID)?;
    let day = core_accounting::expense::planned_date(&format!("{month}-01"))
        .filter(|d| (1970..=9998).contains(&d.year()))
        .ok_or(INVALID)?;
    let from = midnight(day - Duration::days(day.weekday().number_days_from_sunday() as i64));
    let to = from + 42 * DAY;
    let mut rows = vec![];
    for event in events(&mut a).await? {
        let times = event.details.starts(from, to)?;
        if times.is_empty() {
            continue;
        }
        let mut row = json!(event);
        row["starts"] = json!(times);
        row["editable"] = json!(event.editable(&a));
        rows.push(row);
    }
    let mut deadlines = deadlines(&mut a)
        .await?
        .into_iter()
        .filter(|v| v["start"].as_i64().is_some_and(|t| (from..to).contains(&t)))
        .collect::<Vec<_>>();
    deadlines.extend(council(&mut a, from, to).await?);
    let calendars:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'kind',kind)
 FROM rooms WHERE id=ANY($1) AND kind IN ('plaza','department','project') ORDER BY CASE kind WHEN 'plaza' THEN 0 WHEN 'department' THEN 1 ELSE 2 END,name")
 .bind(a.rooms()).fetch_all(&mut *a.tx).await?;
    let mut rooms = vec![];
    for mut c in calendars {
        let id: Uuid = serde_json::from_value(c["id"].clone()).map_err(|_| INTERNAL)?;
        c["members"] = json!(chat::members(&mut a, id, true).await?);
        rooms.push(c);
    }
    let docs:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'title',title,'version',version)
 FROM official_records WHERE org_id=$1 AND term_id=$2 AND kind='document' ORDER BY published_at DESC,id DESC")
 .bind(a.org()).bind(a.term()).fetch_all(&mut *a.tx).await?;
    Ok(Json(
        json!({"month":a.filters.month,"rooms":rooms,"documents":docs,"events":rows,"deadlines":deadlines}),
    ))
}
pub(super) async fn body(req: Request) -> AuthResult<Value> {
    let Json(v) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        Json::<Value>::from_request(req, &()),
    )
    .await
    .map_err(|_| INVALID)?
    .map_err(|_| INVALID)?;
    if !v.is_object() {
        return Err(INVALID);
    }
    Ok(v)
}
async fn change(mut a: Actor, req: Request) -> AuthResult {
    allowed(&a)?;
    let key = request_key(req.headers())?;
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let b = body(req).await?;
    let retry =
        approval::replay::Submission::with_tag(key, &format!("Calendar{method}"), &path, &b)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("calendar/{}", a.term()))
        .execute(&mut *a.tx)
        .await?;
    let old = if let Some(id) = a.target.event_id {
        let row:Option<(Uuid,Option<Uuid>,i32,bool)>=sqlx::query_as("SELECT created_by,room_id,revision,deleted FROM events WHERE org_id=$1 AND term_id=$2 AND id=$3 FOR UPDATE")
 .bind(a.org()).bind(a.term()).bind(id).fetch_optional(&mut *a.tx).await?;
        let (owner, room, rev, deleted) = row.ok_or(MISSING)?;
        if let Some(r) = room {
            if a.grants.get(&r) != Some(&RoomAccess::Write) || (owner != a.user() && !leader(&a)) {
                return Err(DENIED);
            }
        } else if owner != a.user() {
            return Err(MISSING);
        }
        Some((id, room, rev, deleted, owner))
    } else {
        None
    };
    let input = if method != Method::DELETE {
        let v: Input = serde_json::from_value(b.clone()).map_err(|_| INVALID)?;
        v.details.validate()?;
        if let Some(id) = v.room_id {
            if a.grants.get(&id) != Some(&RoomAccess::Write)
                || !sqlx::query_scalar::<_, bool>(
                    "SELECT kind IN ('plaza','department','project') FROM rooms WHERE id=$1",
                )
                .bind(id)
                .fetch_one(&mut *a.tx)
                .await?
            {
                return Err(DENIED);
            }
            let members = chat::members(&mut a, id, true).await?;
            if v.details
                .attendees
                .iter()
                .any(|u| !members.iter().any(|p| p.id == *u))
            {
                return Err(DENIED);
            }
        } else if !v.details.attendees.is_empty() {
            return Err(INVALID);
        }
        if let Some(id) = v.details.record_id {
            let ok:bool=sqlx::query_scalar("SELECT EXISTS (SELECT FROM official_records WHERE org_id=$1 AND term_id=$2 AND id=$3 AND kind='document')").bind(a.org()).bind(a.term()).bind(id).fetch_one(&mut *a.tx).await?;
            if !ok {
                return Err(INVALID);
            }
        }
        if old.is_some_and(|(_, r, _, _, owner)| r != v.room_id && owner != a.user()) {
            return Err(DENIED);
        }
        Some(v)
    } else {
        None
    };
    if let Some(saved) = retry.previous(&mut a).await? {
        return Ok(Json(saved));
    }
    let (id, revision, action) = if let Some((id, _, rev, deleted, _)) = old {
        if deleted || b["revision"] != rev {
            return Err(CONFLICT);
        }
        let action = if let Some(v) = input {
            sqlx::query("UPDATE events SET room_id=$2,details=$3,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
 .bind(id).bind(v.room_id).bind(json!(v.details)).execute(&mut *a.tx).await?;
            "EVENT_CHANGED"
        } else {
            sqlx::query("UPDATE events SET deleted=true,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(id).execute(&mut *a.tx).await?;
            "EVENT_DELETED"
        };
        (id, rev + 1, action)
    } else {
        let v = input.ok_or(INVALID)?;
        if v.revision.is_some() {
            return Err(INVALID);
        }
        let id:Uuid=sqlx::query_scalar("INSERT INTO events(org_id,term_id,created_by,room_id,details) VALUES($1,$2,$3,$4,$5) RETURNING id")
 .bind(a.org()).bind(a.term()).bind(a.user()).bind(v.room_id).bind(json!(v.details)).fetch_one(&mut *a.tx).await?;
        (id, 1, "EVENT_CREATED")
    };
    let saved = json!({"id":id,"revision":revision});
    approval::audit(&mut a, action, "event", id, None, &saved).await?;
    retry.save(&mut a, &saved).await?;
    a.tx.commit().await?;
    Ok(Json(saved))
}
pub(super) async fn due(a: &mut Actor, now: i64) -> AuthResult<Vec<Value>> {
    let mut out = vec![];
    let reads:Vec<(Uuid,i32,i64)>=sqlx::query_as("SELECT r.event_id,r.revision,r.occurrence FROM event_reads r JOIN events e ON e.id=r.event_id WHERE r.user_id=$1 AND e.term_id=$2 AND r.occurrence>=$3")
 .bind(a.user()).bind(a.term()).bind(now-DAY).fetch_all(&mut *a.tx).await?;
    for e in events(a).await? {
        let Some(minutes) = e.details.reminder else {
            continue;
        };
        if e.created_by != a.user() && !e.details.attendees.contains(&a.user()) {
            continue;
        }
        for t in e.details.starts(now - DAY, now + minutes * 60 + 1)? {
            if t >= now - DAY && t >= e.changed && !reads.contains(&(e.id, e.revision, t)) {
                out.push(
                    json!({"id":e.id,"revision":e.revision,"start":t,"title":e.details.title}),
                );
            }
        }
    }
    out.sort_by_key(|v| v["start"].as_i64());
    Ok(out)
}
async fn reminders(mut a: Actor) -> AuthResult {
    allowed(&a)?;
    Ok(Json(
        json!({"items":due(&mut a,OffsetDateTime::now_utc().unix_timestamp()).await?}),
    ))
}
async fn ack(mut a: Actor, req: Request) -> AuthResult {
    allowed(&a)?;
    let b = body(req).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    for item in due(&mut a, now).await? {
        if ["id", "revision", "start"]
            .iter()
            .all(|k| b[*k] == item[*k])
        {
            sqlx::query("INSERT INTO event_reads(event_id,revision,occurrence,user_id) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
 .bind(serde_json::from_value::<Uuid>(b["id"].clone()).map_err(|_|INVALID)?).bind(b["revision"].as_i64().ok_or(INVALID)? as i32)
 .bind(b["start"].as_i64().ok_or(INVALID)?).bind(a.user()).execute(&mut *a.tx).await?;
            break;
        }
    }
    a.tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn series(rule: &str) -> AuthResult<Details> {
        let start = midnight(core_accounting::expense::planned_date("2028-01-31").ok_or(INVALID)?);
        serde_json::from_value(
            json!({"title":"회의","start":start,"end":start+DAY,"all_day":true,"repeat":rule}),
        )
        .map_err(|_| INVALID)
    }
    #[test]
    fn monthly_skips_missing_dates_instead_of_drifting() -> AuthResult<()> {
        let d = series("monthly")?;
        let dates = d.starts(d.start, d.start + 91 * DAY)?;
        assert_eq!(dates, vec![d.start, d.start + 60 * DAY]);
        Ok(())
    }
    #[test]
    fn biweekly_occurrences_overlap_only_the_requested_range() -> AuthResult<()> {
        let mut d = series("biweekly")?;
        d.end += DAY;
        assert_eq!(
            d.starts(d.start + DAY, d.start + 28 * DAY)?,
            vec![d.start, d.start + 14 * DAY]
        );
        assert!(d.starts(d.end, d.start + 14 * DAY)?.is_empty());
        d.validate()?;
        d.end += 60;
        assert!(d.validate().is_err());
        Ok(())
    }
}

//! Assignment changes are serialized with completion under the term's task lock.
use super::*;
use time::Date;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExamPeriods {
    revision: i32,
    periods: Vec<String>,
}
type Change = (Uuid, &'static str, Option<Value>, Value);

pub(super) async fn exams(a: &mut Actor, body: Value) -> AuthResult<Change> {
    if !chair(a) {
        return Err(DENIED);
    }
    let req: ExamPeriods = serde_json::from_value(body).map_err(|_| INVALID)?;
    if req.periods.len() > 4 {
        return Err(INVALID);
    }
    let mut periods = req
        .periods
        .iter()
        .map(|s| planned_date(s).ok_or(INVALID))
        .collect::<AuthResult<Vec<_>>>()?;
    periods.sort_unstable();
    if periods.windows(2).any(|p| (p[1] - p[0]).whole_days() < 14) {
        return Err(INVALID);
    }
    let old:Value=sqlx::query_scalar("SELECT coalesce((SELECT jsonb_build_object('revision',revision,'periods',periods)
        FROM work_exams WHERE org_id=$1 AND term_id=$2 ORDER BY revision DESC LIMIT 1),'{\"revision\":0,\"periods\":[]}'::jsonb)")
        .bind(a.org()).bind(a.term()).fetch_one(&mut *a.tx).await?;
    if old["revision"] != req.revision {
        return Err(CONFLICT);
    }
    let (start, end): (Date, Date) =
        sqlx::query_as("SELECT starts_on,ends_on FROM terms WHERE org_id=$1 AND id=$2")
            .bind(a.org())
            .bind(a.term())
            .fetch_one(&mut *a.tx)
            .await?;
    if periods
        .iter()
        .any(|&d| d < start || (end - d).whole_days() < 13)
    {
        return Err(INVALID);
    }
    let saved: Value = sqlx::query_scalar(
        "INSERT INTO work_exams(org_id,term_id,revision,periods,actor) VALUES($1,$2,$3,$4,$5)
        RETURNING jsonb_build_object('revision',revision,'periods',periods)",
    )
    .bind(a.org())
    .bind(a.term())
    .bind(req.revision + 1)
    .bind(periods)
    .bind(a.user())
    .fetch_one(&mut *a.tx)
    .await?;
    Ok((a.term(), "WORK_EXAMS_CHANGED", Some(old), saved))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Request {
        reason: String,
    },
    Accept,
    Decline,
    Cancel,
    Reassign {
        owner_id: Uuid,
        backup_id: Uuid,
        due: String,
        minutes_id: Option<Uuid>,
    },
    Weight {
        weight: i16,
    },
}
#[derive(FromRow)]
struct Task {
    owner_id: Uuid,
    backup_id: Option<Uuid>,
    weight: Option<i16>,
    due_on: Date,
    revision: i32,
    minutes: bool,
    done: bool,
    handoff: Option<String>,
    reason: Option<String>,
    stage: i32,
    second_on: Option<Date>,
    today: Date,
}
impl Task {
    fn state(&self, id: Uuid) -> Value {
        json!({"id":id,"owner_id":self.owner_id,"backup_id":self.backup_id,
            "weight":self.weight,"due":self.due_on.to_string(),"revision":self.revision,
            "handoff":self.handoff,"done":self.done})
    }
}

pub(super) async fn adjust(a: &mut Actor, id: Uuid, mut body: Value) -> AuthResult<Change> {
    let version = body
        .as_object_mut()
        .and_then(|v| v.remove("revision"))
        .ok_or(INVALID)?;
    let op: Operation = serde_json::from_value(body).map_err(|_| INVALID)?;
    let mut t:Task=sqlx::query_as("SELECT owner_id,backup_id,weight,due_on,revision,minutes,completed_at IS NOT NULL done,
        handoff,reason,s.stage,s.second_on,(now() AT TIME ZONE 'Asia/Seoul')::date today
        FROM work_items w JOIN work_stages($1,$2) s ON s.task=w.id WHERE w.org_id=$1 AND w.term_id=$2 AND w.id=$3")
        .bind(a.org()).bind(a.term()).bind(id).fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
    let owner = a.user() == t.owner_id;
    let backup = t.backup_id == Some(a.user());
    let involved = owner || backup;
    if !(involved || chair(a) && (t.stage >= 2 || t.handoff.as_deref() == Some("declined"))) {
        return Err(MISSING);
    }
    if version != t.revision {
        return Err(CONFLICT);
    }
    if !match op {
        Operation::Request { .. } | Operation::Weight { .. } | Operation::Cancel => owner,
        Operation::Accept | Operation::Decline => backup,
        Operation::Reassign { .. } => chair(a) || involved,
    } {
        return Err(MISSING);
    }
    if t.done != matches!(op, Operation::Weight { .. })
        || t.weight.is_none()
        || t.backup_id.is_none()
    {
        return Err(CONFLICT);
    }
    let before = t.state(id);
    let mut previous = None;
    let mut second = None;
    let mut record = None;
    let (code, action) = match op {
        Operation::Request { reason } => {
            if t.handoff.is_some() || t.due_on < t.today {
                return Err(CONFLICT);
            }
            if reason.chars().any(char::is_control) {
                return Err(INVALID);
            }
            t.reason = Some(nonempty(&reason, 160)?.to_owned());
            t.handoff = Some("requested".to_owned());
            ("request", "TASK_HANDOFF_REQUESTED")
        }
        Operation::Cancel => {
            if t.handoff.is_none() {
                return Err(CONFLICT);
            }
            t.handoff = None;
            t.reason = None;
            ("cancel", "TASK_HANDOFF_CANCELLED")
        }
        Operation::Accept => {
            if t.handoff.as_deref() != Some("requested") {
                return Err(CONFLICT);
            }
            t.backup_id = Some(t.owner_id);
            t.owner_id = a.user();
            t.reason = None;
            t.handoff = None;
            ("accept", "TASK_HANDOFF_ACCEPTED")
        }
        Operation::Decline => {
            if t.handoff.as_deref() != Some("requested") {
                return Err(CONFLICT);
            }
            t.handoff = Some("declined".to_owned());
            ("decline", "TASK_HANDOFF_DECLINED")
        }
        Operation::Reassign {
            owner_id,
            backup_id,
            due,
            minutes_id,
        } => {
            if t.handoff.as_deref() != Some("declined") && t.stage < 3 {
                return Err(CONFLICT);
            }
            let due = planned_date(&due).ok_or(INVALID)?;
            if due < t.today || owner_id == backup_id || owner_id == t.owner_id {
                return Err(INVALID);
            }
            let eligible = people(a).await?;
            let valid = |id| eligible.iter().any(|p| p["id"] == json!(id));
            if !valid(owner_id)
                || !valid(backup_id)
                || (!chair(a) && (!valid(t.owner_id) || !valid(t.backup_id.ok_or(INVALID)?)))
            {
                return Err(DENIED);
            }
            if t.stage >= 3 && minutes_id.is_none() {
                return Err(INVALID);
            }
            if let Some(mid) = minutes_id {
                let ok:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM record_versions WHERE org_id=$1 AND term_id=$2 AND id=$3
                    AND kind='minutes' AND status='Confirmed' AND published_at IS NOT NULL
                    AND ($4::date IS NULL OR (published_at AT TIME ZONE 'Asia/Seoul')::date >= $4))")
                    .bind(a.org()).bind(a.term()).bind(mid).bind(t.second_on).fetch_one(&mut *a.tx).await?;
                if !ok {
                    return Err(INVALID);
                }
            }
            record = minutes_id;
            previous = Some(t.owner_id);
            second = t.second_on;
            t.owner_id = owner_id;
            t.backup_id = Some(backup_id);
            t.due_on = due;
            t.handoff = None;
            t.reason = None;
            ("reassign", "TASK_REASSIGNED")
        }
        Operation::Weight { weight } => {
            if !matches!(weight, 1 | 2 | 3 | 5) || Some(weight) == t.weight {
                return Err(INVALID);
            }
            t.weight = Some(weight);
            ("weight", "TASK_WEIGHT_CORRECTED")
        }
    };
    t.revision += 1;
    sqlx::query(
        "INSERT INTO task_progress(id,assigned_id,meeting_task_id,revision)
        VALUES($1,$2,$3,$4) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision",
    )
    .bind(id)
    .bind((!t.minutes).then_some(id))
    .bind(t.minutes.then_some(id))
    .bind(t.revision)
    .execute(&mut *a.tx)
    .await?;
    sqlx::query("INSERT INTO work_changes(id,revision,actor,operation,owner_id,backup_id,weight,due_on,handoff,reason,prev_owner,prev_second,minutes_id)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
        .bind(id).bind(t.revision).bind(a.user()).bind(code).bind(t.owner_id).bind(t.backup_id)
        .bind(t.weight).bind(t.due_on).bind(&t.handoff).bind(&t.reason).bind(previous).bind(second).bind(record).execute(&mut *a.tx).await?;
    let mut saved = t.state(id);
    if let Some(mid) = record {
        saved["minutes_id"] = json!(mid);
    }
    Ok((id, action, Some(before), saved))
}

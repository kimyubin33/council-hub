use super::*;
use time::Date;

pub(super) async fn data(a: &mut Actor) -> AuthResult<Value> {
    Ok(sqlx::query_scalar(include_str!("weekly.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(chair(a))
        .fetch_one(&mut *a.tx)
        .await?)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Schedule {
        revision: i32,
        first_day: String,
        at_minute: i32,
        every_weeks: i32,
    },
    Check {
        revision: i32,
        monday: String,
        finished: String,
        planned: String,
        blocked: String,
    },
}

pub(super) async fn update(mut a: Actor, req: Request) -> AuthResult {
    if !active(&a) {
        return Err(DENIED);
    }
    let key = request_key(req.headers())?;
    let body = calendar::body(req).await?;
    let retry = approval::replay::Submission::with_tag(key, "Weekly", "/api/v1/weekly", &body)?;
    let input: Input = serde_json::from_value(body).map_err(|_| INVALID)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("weekly/{}", a.term()))
        .execute(&mut *a.tx)
        .await?;
    if let Some(result) = retry.previous(&mut a).await? {
        return Ok(Json(result));
    }
    let (today,monday,start,end):(Date,Date,Date,Date)=sqlx::query_as(
        "SELECT (now() AT TIME ZONE 'Asia/Seoul')::date,date_trunc('week',now() AT TIME ZONE 'Asia/Seoul')::date,starts_on,ends_on FROM terms WHERE org_id=$1 AND id=$2")
        .bind(a.org()).bind(a.term()).fetch_one(&mut *a.tx).await?;
    if today < start || today > end {
        return Err(CONFLICT);
    }
    let (action, receipt) = match input {
        Input::Schedule {
            revision,
            first_day,
            at_minute,
            every_weeks,
        } => {
            if !chair(&a) {
                return Err(DENIED);
            }
            let last:i32=sqlx::query_scalar("SELECT coalesce(max(revision),0) FROM council_schedules WHERE org_id=$1 AND term_id=$2")
                .bind(a.org()).bind(a.term()).fetch_one(&mut *a.tx).await?;
            if revision != last {
                return Err(CONFLICT);
            }
            let first = planned_date(&first_day).ok_or(INVALID)?;
            let effective = if last == 0 {
                monday
            } else {
                monday + time::Duration::days(7)
            };
            if first < today.max(effective)
                || first > end
                || !matches!(every_weeks, 2 | 4)
                || !(0..1440).contains(&at_minute)
            {
                return Err(INVALID);
            }
            sqlx::query("INSERT INTO council_schedules(org_id,term_id,revision,first_day,at_minute,every_weeks,effective,created_by)
                VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
                .bind(a.org()).bind(a.term()).bind(last+1).bind(first).bind(at_minute).bind(every_weeks).bind(effective).bind(a.user())
                .execute(&mut *a.tx).await?;
            (
                "COUNCIL_SCHEDULED",
                json!({"revision":last+1,"first_day":first_day,"at_minute":at_minute,"every_weeks":every_weeks}),
            )
        }
        Input::Check {
            revision,
            monday: date,
            finished,
            planned,
            blocked,
        } => {
            if planned_date(&date) != Some(monday) {
                return Err(CONFLICT);
            }
            let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM council_weeks WHERE org_id=$1 AND term_id=$2 AND monday=$3 AND regular_on IS NULL)")
                .bind(a.org()).bind(a.term()).bind(monday).fetch_one(&mut *a.tx).await?;
            if !valid {
                return Err(CONFLICT);
            }
            let last:i32=sqlx::query_scalar("SELECT coalesce(max(revision),0) FROM weekly_notes WHERE org_id=$1 AND term_id=$2 AND monday=$3 AND user_id=$4")
                .bind(a.org()).bind(a.term()).bind(monday).bind(a.user()).fetch_one(&mut *a.tx).await?;
            if last != revision {
                return Err(CONFLICT);
            }
            for s in [&finished, &planned, &blocked] {
                nonempty(s, 300)?;
                if s.contains(['\r', '\n']) {
                    return Err(INVALID);
                }
            }
            sqlx::query("INSERT INTO weekly_notes(org_id,term_id,monday,user_id,revision,finished,planned,blocked)
                VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
                .bind(a.org()).bind(a.term()).bind(monday).bind(a.user()).bind(last+1)
                .bind(finished.trim()).bind(planned.trim()).bind(blocked.trim()).execute(&mut *a.tx).await?;
            ("WEEKLY_CHECKED", json!({"revision":last+1,"monday":date}))
        }
    };
    let id = a.term();
    approval::audit(&mut a, action, "weekly", id, None, &receipt).await?;
    retry.save(&mut a, &receipt).await?;
    a.tx.commit().await?;
    Ok(Json(receipt))
}

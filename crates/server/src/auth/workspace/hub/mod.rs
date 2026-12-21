use super::super::{CONFLICT, nonempty};
use super::*;
use core_accounting::expense::planned_date;
use time::OffsetDateTime;
mod settings;
mod weekly;
mod work;
pub(super) use settings::prefs;

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .route("/api/v1/hub", read(home))
        .route("/api/v1/weekly", write(MethodFilter::PUT, weekly::update))
        .route("/api/v1/hub/read", write(MethodFilter::PUT, ack))
        .route(
            "/api/v1/tasks",
            read(tasks).merge(write(MethodFilter::POST.or(MethodFilter::PUT), change)),
        )
        .route(
            "/api/v1/tasks/{task_id}",
            write(MethodFilter::PATCH, change),
        )
        .route("/api/v1/find", read(find))
        .route(
            "/api/v1/preferences",
            read(settings::profile).merge(write(MethodFilter::PUT, settings::save)),
        )
        .route("/api/v1/audit-log/changes", read(settings::audit))
}

fn active(a: &Actor) -> bool {
    !a.member.archived && !matches!(a.member.role, Role::Admin | Role::Auditor)
}
fn chair(a: &Actor) -> bool {
    matches!(a.member.role, Role::President | Role::VicePresident)
}

async fn home(mut a: Actor) -> AuthResult {
    let prefs = settings::prefs(&mut a).await?;
    let rules = rules::current(&mut a).await?;
    if !active(&a) {
        return Ok(Json(json!({"prefs":prefs,"rules":rules})));
    }
    let start =
        (OffsetDateTime::now_utc().unix_timestamp() + 32400).div_euclid(86400) * 86400 - 32400;
    let mut v: Value = sqlx::query_scalar(include_str!("home.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(chair(&a) || a.member.role == Role::Treasurer)
        .bind(a.member.department_id.map(Uuid::from))
        .bind(a.member.role == Role::Treasurer)
        .fetch_one(&mut *a.tx)
        .await?;
    v["events"] = json!(calendar::week(&mut a, start).await?);
    v["notices"] = json!(notices(&mut a).await?);
    v["weekly"] = weekly::data(&mut a).await?;
    v["council"] = sqlx::query_scalar::<_, Value>(include_str!("council.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(a.rooms())
        .bind(chair(&a))
        .fetch_one(&mut *a.tx)
        .await?;
    v["workload"] = sqlx::query_scalar::<_, Value>(include_str!("workload.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(chair(&a))
        .fetch_one(&mut *a.tx)
        .await?;
    v["prefs"] = prefs;
    v["rules"] = rules;
    Ok(Json(v))
}

pub(super) async fn notices(a: &mut Actor) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar(include_str!("notices.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(a.member.role == Role::Treasurer)
        .bind(chair(a))
        .fetch_all(&mut *a.tx)
        .await?)
}
async fn ack(mut a: Actor, req: Request) -> AuthResult {
    if !active(&a) {
        return Err(DENIED);
    }
    let body = calendar::body(req).await?;
    let key = body["key"].as_str().ok_or(INVALID)?;
    if !notices(&mut a).await?.iter().any(|v| v["key"] == key) {
        return Err(MISSING);
    }
    sqlx::query("INSERT INTO work_notice_reads VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(key)
        .execute(&mut *a.tx)
        .await?;
    a.tx.commit().await?;
    Ok(Json(json!({"read":true})))
}
async fn people(a: &mut Actor) -> AuthResult<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',u.id,'name',u.name,'department',d.name)
        FROM memberships m JOIN users u ON m.user_id=u.id LEFT JOIN departments d ON d.id=m.department_id
        WHERE m.org_id=$1 AND m.term_id=$2 AND m.revoked_at IS NULL AND u.disabled_at IS NULL
        AND m.role NOT IN ('ADMIN','AUDITOR') AND ($3 OR m.department_id=$4)
        ORDER BY u.name,u.id FOR SHARE OF m,u")
        .bind(a.org()).bind(a.term()).bind(chair(a)).bind(a.member.department_id.map(Uuid::from))
        .fetch_all(&mut *a.tx).await?)
}

async fn tasks(mut a: Actor) -> AuthResult {
    if !active(&a) {
        return Err(DENIED);
    }
    let rows: Vec<Value> = sqlx::query_scalar(include_str!("tasks.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(chair(&a))
        .fetch_all(&mut *a.tx)
        .await?;
    let people = people(&mut a).await?;
    Ok(Json(
        json!({"tasks":rows,"people":people,"me":a.user(),"chair":chair(&a)}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTask {
    title: String,
    owner_id: Uuid,
    backup_id: Uuid,
    weight: i16,
    due: String,
    record_id: Option<Uuid>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    revision: i32,
    done: bool,
}

async fn change(mut a: Actor, req: Request) -> AuthResult {
    if !active(&a) {
        return Err(DENIED);
    }
    let key = request_key(req.headers())?;
    let exams = req.method() == axum::http::Method::PUT;
    let path = req.uri().path().to_owned();
    let body = calendar::body(req).await?;
    let retry = approval::replay::Submission::with_tag(
        key,
        if exams { "ExamPeriods" } else { "Task" },
        &path,
        &body,
    )?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("tasks/{}", a.term()))
        .execute(&mut *a.tx)
        .await?;
    if let Some(saved) = retry.previous(&mut a).await? {
        return Ok(Json(saved));
    }
    let (id, action, before, saved) = if exams {
        work::exams(&mut a, body).await?
    } else if let Some(id) = a.target.task_id
        && body.get("op").is_some()
    {
        work::adjust(&mut a, id, body).await?
    } else if let Some(id) = a.target.task_id {
        let v: Update = serde_json::from_value(body).map_err(|_| INVALID)?;
        let (revision,minutes,done,pending):(i32,bool,bool,bool)=sqlx::query_as("SELECT revision,minutes,completed_at IS NOT NULL,handoff IS NOT NULL FROM work_items WHERE org_id=$1 AND term_id=$2 AND id=$3 AND owner_id=$4")
            .bind(a.org()).bind(a.term()).bind(id).bind(a.user()).fetch_optional(&mut *a.tx).await?.ok_or(MISSING)?;
        if revision != v.revision || done == v.done || pending {
            return Err(CONFLICT);
        }
        sqlx::query("INSERT INTO task_progress(id,assigned_id,meeting_task_id,completed_at,revision)
            VALUES($1,$2,$3,CASE WHEN $4 THEN clock_timestamp() END,$5)
            ON CONFLICT(id) DO UPDATE SET completed_at=excluded.completed_at,revision=excluded.revision")
            .bind(id).bind((!minutes).then_some(id)).bind(minutes.then_some(id)).bind(v.done).bind(revision+1).execute(&mut *a.tx).await?;
        (
            id,
            if v.done {
                "TASK_COMPLETED"
            } else {
                "TASK_REOPENED"
            },
            Some(json!({"revision":revision,"done":done})),
            json!({"id":id,"revision":revision+1,"done":v.done}),
        )
    } else {
        let v: NewTask = serde_json::from_value(body).map_err(|_| INVALID)?;
        let title = nonempty(&v.title, 160)?;
        if planned_date(&v.due).is_none()
            || !matches!(v.weight, 1 | 2 | 3 | 5)
            || v.backup_id == v.owner_id
        {
            return Err(INVALID);
        }
        let list = people(&mut a).await?;
        if ![v.owner_id, v.backup_id]
            .into_iter()
            .all(|x| list.iter().any(|p| p["id"] == json!(x)))
        {
            return Err(DENIED);
        }
        if let Some(r)=v.record_id && !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM official_records WHERE org_id=$1 AND term_id=$2 AND id=$3 AND kind IN ('minutes','document'))")
            .bind(a.org()).bind(a.term()).bind(r).fetch_one(&mut *a.tx).await?{return Err(INVALID);}
        let id:Uuid=sqlx::query_scalar("INSERT INTO assigned_tasks(org_id,term_id,created_by,owner_id,backup_id,weight,title,due_on,record_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8::text::date,$9) RETURNING id")
            .bind(a.org()).bind(a.term()).bind(a.user()).bind(v.owner_id).bind(v.backup_id).bind(v.weight).bind(title).bind(v.due).bind(v.record_id).fetch_one(&mut *a.tx).await?;
        (
            id,
            "TASK_CREATED",
            None,
            json!({"id":id,"revision":1,"done":false}),
        )
    };
    approval::audit(
        &mut a,
        action,
        if exams { "work_exams" } else { "task" },
        id,
        before,
        &saved,
    )
    .await?;
    retry.save(&mut a, &saved).await?;
    a.tx.commit().await?;
    Ok(Json(saved))
}

async fn find(mut a: Actor) -> AuthResult {
    if !a.member.can_read_records() {
        return Err(DENIED);
    }
    let q = a.filters.q.as_deref().ok_or(INVALID)?;
    let (mode, word) = if let Some(v) = q.strip_prefix('@') {
        ("person", v)
    } else if let Some(v) = q.strip_prefix('#') {
        ("department", v)
    } else if let Some(v) = q.strip_prefix("증빙 ") {
        ("receipt", v)
    } else if q == "결정" || q.starts_with("결정 ") {
        ("decision", q.trim_start_matches("결정").trim())
    } else {
        ("text", q)
    };
    let rows: Vec<Value> = sqlx::query_scalar(include_str!("find.sql"))
        .bind(a.org())
        .bind(a.term())
        .bind(a.user())
        .bind(a.rooms())
        .bind(mode)
        .bind(if mode == "decision" && word.is_empty() {
            ""
        } else {
            nonempty(word, 120)?
        })
        .bind(active(&a))
        .bind(chair(&a) || matches!(a.member.role, Role::Auditor | Role::Treasurer))
        .fetch_all(&mut *a.tx)
        .await?;
    Ok(Json(json!({"items":rows})))
}

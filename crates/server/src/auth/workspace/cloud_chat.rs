//! Term-scoped cloud chat. Admission and the hold share the actor transaction.
//! No database connection is held during the upstream HTTP request.
use super::*;
mod context;
mod finance;
mod grounded;
mod interpret;
mod minutes;
mod precheck;
use crate::cloud::{Cloud, Turn, prepare};
use crate::storage::FileStore;
use ai::{Call, Task};
use axum::{
    Extension,
    response::{
        Sse,
        sse::{Event, KeepAlive},
    },
    routing::post,
};
use core_types::{ErrorCode, Money};
use db::ai_usage::PgUsage;
use futures_util::{StreamExt, stream};
use std::convert::Infallible;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

const DISABLED: HttpError = HttpError(ErrorCode::AiDisabled);

pub(super) fn routes() -> Router<Option<Auth>> {
    Router::new()
        .route(
            "/api/v1/ai/interpret",
            post(interpret::ask).layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/rooms/{room_id}/ai/minutes",
            post(minutes::draft).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/api/v1/ai/figures",
            post(finance::figures).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/api/v1/ai/finance",
            post(finance::explain).layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/ai/precheck",
            post(precheck::review).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route("/api/v1/ai/usage", get(usage))
        .route("/api/v1/rooms/{room_id}/ai/usage", get(usage))
        .route(
            "/api/v1/rooms/{room_id}/ai/context",
            post(context::local).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/api/v1/rooms/{room_id}/ai/chat",
            post(chat).layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/ai/chat",
            post(chat).layer(DefaultBodyLimit::max(32 * 1024)),
        )
}

fn check(a: &Actor) -> AuthResult<()> {
    if a.member.archived || matches!(a.member.role, Role::Admin | Role::Auditor) {
        return Err(DENIED);
    }
    if a.target.room_id.is_some() {
        a.require_room(false)?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    provider: String,
    #[serde(default = "chat_task")]
    task: Task,
    messages: Vec<Turn>,
    #[serde(default = "default_output")]
    max_output_tokens: u32,
}
fn chat_task() -> Task {
    Task::Chat
}
fn default_output() -> u32 {
    1024
}

#[derive(sqlx::FromRow)]
struct Report {
    at_time: OffsetDateTime,
    month: String,
    enabled: bool,
    #[sqlx(try_from = "i64")]
    organisation: Money,
    #[sqlx(try_from = "i64")]
    personal: Money,
    #[sqlx(try_from = "i64")]
    org_spent: Money,
    #[sqlx(try_from = "i64")]
    org_held: Money,
    #[sqlx(try_from = "i64")]
    user_spent: Money,
    #[sqlx(try_from = "i64")]
    user_held: Money,
    input_tokens: i64,
    output_tokens: i64,
}

async fn report(a: &mut Actor) -> AuthResult<Report> {
    Ok(sqlx::query_as(
        "SELECT statement_timestamp() AS at_time,
          to_char(statement_timestamp() AT TIME ZONE 'Asia/Seoul','YYYY-MM') AS month,
          limits.*,totals.*
         FROM ai_limits($1) limits CROSS JOIN (
          SELECT coalesce(sum(spent),0)::bigint AS org_spent,
                 coalesce(sum(held),0)::bigint AS org_held,
                 coalesce(sum(spent) FILTER (WHERE member_id=$2),0)::bigint AS user_spent,
                 coalesce(sum(held) FILTER (WHERE member_id=$2),0)::bigint AS user_held,
                 coalesce(sum(input_count) FILTER (WHERE member_id=$2),0)::bigint AS input_tokens,
                 coalesce(sum(output_count) FILTER (WHERE member_id=$2),0)::bigint AS output_tokens
          FROM ai_month($1,statement_timestamp())
         ) totals",
    )
    .bind(a.org())
    .bind(a.user())
    .fetch_one(&mut *a.tx)
    .await?)
}

fn remaining(limit: Money, spent: Money, held: Money) -> Money {
    limit
        .checked_sub(spent)
        .and_then(|n| n.checked_sub(held))
        .unwrap_or(Money::ZERO)
}

fn totals(limit: Money, spent: Money, held: Money) -> Value {
    json!({"limit_won":limit,"spent_won":spent,"held_won":held,
        "remaining_won":remaining(limit,spent,held),
        "warning":limit>Money::ZERO && spent.won()>=(limit.won()*4+4)/5})
}

async fn usage(mut a: Actor, Extension(cloud): Extension<Cloud>) -> AuthResult {
    check(&a)?;
    let local = hub::prefs(&mut a).await?["local_ai"] == true;
    let r = report(&mut a).await?;
    let models: Vec<_> = cloud
        .models()
        .filter(|_| r.enabled)
        .map(|m| json!({"provider":m.provider().key(),"model":m.name()}))
        .collect();
    Ok(Json(
        json!({"enabled":!models.is_empty(),"models":models,"month":r.month,"local_ai":local,
        "organisation":totals(r.organisation,r.org_spent,r.org_held),
        "personal":totals(r.personal,r.user_spent,r.user_held),
        "input_tokens":r.input_tokens,"output_tokens":r.output_tokens}),
    ))
}

async fn reserve(
    mut a: Actor,
    call: Call,
    model: &ai::Model,
    task: Task,
    hold: Money,
) -> AuthResult<()> {
    // Same lock as joint setting applications, across all terms in one org.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,27))")
        .bind(a.org().to_string())
        .execute(&mut *a.tx)
        .await?;
    let r = report(&mut a).await?;
    if !r.enabled {
        return Err(DISABLED);
    }
    let id = Uuid::from(call.id);
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM ai_usage WHERE id=$1 AND org_id=$2)",
    )
    .bind(id)
    .bind(a.org())
    .fetch_one(&mut *a.tx)
    .await?
    {
        return Err(super::super::CONFLICT);
    }
    if hold > remaining(r.organisation, r.org_spent, r.org_held) {
        return Err(HttpError(ErrorCode::AiMonthlyLimit));
    }
    if hold > remaining(r.personal, r.user_spent, r.user_held) {
        return Err(HttpError(ErrorCode::AiPersonalLimit));
    }
    sqlx::query(
        "INSERT INTO ai_usage(id,org_id,term_id,created_by,created_at,task,provider,model,reserved_won)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id).bind(a.org()).bind(a.term()).bind(a.user()).bind(r.at_time)
        .bind(task.key()).bind(model.provider().key()).bind(model.name()).bind(hold.won())
        .execute(&mut *a.tx).await?;
    a.tx.commit().await?;
    Ok(())
}

async fn chat(
    mut a: Actor,
    auth: Auth,
    Extension(cloud): Extension<Cloud>,
    Extension(store): Extension<FileStore>,
    req: Request,
) -> AuthResult<impl axum::response::IntoResponse> {
    let call = identify(&a, &req)?;
    let body = calendar::body(req).await?;
    let (input, sources) = if a.target.room_id.is_some() {
        context::cloud(&mut a, &store, body).await?
    } else {
        (
            serde_json::from_value(body).map_err(|_| INVALID)?,
            Vec::new(),
        )
    };
    // Dedicated tasks must use server-selected meeting and rule sources.
    if matches!(input.task, Task::InterpretRules | Task::DraftMinutes) {
        return Err(INVALID);
    }
    respond(a, auth, cloud, call, input, sources).await
}

fn identify(a: &Actor, req: &Request) -> AuthResult<Call> {
    check(a)?;
    Ok(Call {
        id: request_key(req.headers())?.parse().map_err(|_| INVALID)?,
        org: a.member.org_id,
        term: a.member.term_id,
        user: a.member.user_id,
    })
}

async fn respond(
    a: Actor,
    auth: Auth,
    cloud: Cloud,
    call: Call,
    input: Input,
    sources: Vec<context::Source>,
) -> AuthResult<impl axum::response::IntoResponse> {
    let request = prepare(input.task, input.messages, input.max_output_tokens).ok_or(INVALID)?;
    let (provider, rates) = cloud.get(&input.provider).ok_or(DISABLED)?;
    let model = provider.model().clone();
    let hold = rates.reserve(&request).ok_or(INVALID)?;
    reserve(a, call, &model, input.task, hold).await?;

    let (tx, rx) = mpsc::channel(8);
    let task = tokio::spawn(async move {
        let log = PgUsage::new(auth.pool);
        ai::run_reserved(provider.as_ref(), &log, call, request, tx).await
    });
    let header = stream::iter([Ok::<_,Infallible>(Event::default().event("start").data(
        json!({
            "id":call.id,"provider":model.provider().key(),"model":model.name(),"reserved_won":hold,"sources":sources
        })
        .to_string(),
    ))]);
    let text = ReceiverStream::new(rx).map(|part| {
        Ok(Event::default()
            .event("delta")
            .data(json!({"text":part}).to_string()))
    });
    let end = stream::once(async move {
        let code = match task.await {
            Ok(Ok(u)) => {
                let data = json!({
                    "input_tokens":u.input_tokens, "output_tokens":u.output_tokens, "cost_won":u.cost
                });
                return Ok(Event::default().event("done").data(data.to_string()));
            }
            Ok(Err(ai::Error::Finish { .. })) => "AI_USAGE_UNCONFIRMED",
            Ok(Err(ai::Error::Provider(ai::ProviderError::Rejected))) => "AI_REJECTED",
            _ => "AI_INTERRUPTED",
        };
        Ok(Event::default()
            .event("error")
            .data(json!({"code":code}).to_string()))
    });
    let events = Sse::new(header.chain(text).chain(end)).keep_alive(KeepAlive::default());
    Ok(([(axum::http::header::CACHE_CONTROL, "no-store")], events))
}

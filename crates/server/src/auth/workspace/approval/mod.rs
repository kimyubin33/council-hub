//! One transaction per command. Login, membership grants and approvals share
//! the same term lock. Only short receipts (never private text) are replayed.
mod bank;
mod budgets;
pub(super) use budgets::ai_budget;
mod closing;
mod documents;
pub(super) use documents::review_material;
mod expenses;
mod ledger;
pub(super) use ledger::ai_entry;
mod mandates;
mod notifications;
mod opening;
mod receipts;
pub(super) mod replay;
mod settings;
mod socket;
mod store;
mod timeline;

use super::super::{CONFLICT, nonempty};
use super::{Actor, Auth, AuthResult, DENIED, INTERNAL, INVALID, MISSING, read};
use crate::HttpError;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request},
    routing::{MethodFilter, MethodRouter, on},
};
use core_approval::{ApprovalError, Delegations};
use core_types::{Member, Role};
pub use notifications::sweep_notifications;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::PgConnection;
use timeline::Timeline;
pub(super) async fn check_rule_change(a: &mut Actor) -> AuthResult<()> {
    let (org, term) = (a.org(), a.term());
    if acting(&mut a.tx, org, term).await? {
        return Err(CONFLICT);
    }
    Ok(())
}
pub(super) async fn acting(db: &mut PgConnection, org: Uuid, term: Uuid) -> AuthResult<bool> {
    Ok(Timeline::load(db, org, term).await?.book.active().is_some())
}
pub(in crate::auth) use timeline::{allow_grant, on_login};
use uuid::Uuid;

impl From<ApprovalError> for HttpError {
    fn from(error: ApprovalError) -> Self {
        use ApprovalError::*;
        match error {
            Forbidden | Suspended => DENIED,
            IncompleteDraft | ReasonTooShort | UnchangedDepartment | InvalidPeriod => INVALID,
            InvalidRoster | RoundOverflow | ClockReversed => INTERNAL,
            _ => CONFLICT,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Command {
    OpenLedger,
    CloseMonth,
    ImportBank,
    MatchBank,
    Reverse,
    Evidence(receipts::Action),
    SubmitExpense,
    ProposeBudget,
    ProposeSetting,
    Create,
    Edit,
    Revise,
    Submit,
    Approve,
    Reject,
    Comment,
    Correct,
    Appoint,
    Consent,
    End,
}

fn endpoint(command: Command) -> MethodRouter<Option<Auth>> {
    let method = match command {
        Command::Edit | Command::Correct => MethodFilter::PATCH,
        _ => MethodFilter::POST,
    };
    on(method, move |actor: Actor, request: Request| {
        execute(actor, request, command)
    })
    .layer(DefaultBodyLimit::max(
        if matches!(
            command,
            Command::SubmitExpense | Command::Evidence(receipts::Action::Upload)
        ) {
            140 * 1024 * 1024
        } else if matches!(command, Command::ImportBank | Command::OpenLedger) {
            4 * 1024 * 1024
        } else {
            256 * 1024
        },
    ))
}

pub(super) fn routes() -> Router<Option<Auth>> {
    use Command::*;
    use receipts::Action::*;
    Router::new()
        .route(
            "/api/v1/openings",
            read(opening::list).merge(endpoint(OpenLedger)),
        )
        .route(
            "/api/v1/closings",
            read(closing::list).merge(endpoint(CloseMonth)),
        )
        .route(
            "/api/v1/closings/{closing_id}/archive",
            axum::routing::get(closing::download),
        )
        .route(
            "/api/v1/reports/settlement",
            axum::routing::get(closing::report),
        )
        .route(
            "/api/v1/bank-statements",
            read(bank::list).merge(endpoint(ImportBank)),
        )
        .route("/api/v1/reconciliations/{statement_id}", read(bank::detail))
        .route(
            "/api/v1/reconciliations/{statement_id}/match",
            endpoint(MatchBank),
        )
        .route("/api/v1/ledger", read(ledger::list))
        .route("/api/v1/ledger/verify", read(ledger::verify))
        .route("/api/v1/ledger/reversals", endpoint(Reverse))
        .route("/api/v1/ledger/{entry_id}", read(ledger::detail))
        .route(
            "/api/v1/expenses/{expense_id}/receipts",
            read(receipts::expense).merge(endpoint(Evidence(Upload))),
        )
        .route(
            "/api/v1/expenses/{expense_id}/settlement",
            endpoint(Evidence(Settle)),
        )
        .route(
            "/api/v1/expenses/{expense_id}/finalize",
            endpoint(Evidence(Finalize)),
        )
        .route("/api/v1/receipts", read(receipts::queue))
        .route("/api/v1/receipts/{receipt_id}", read(receipts::original))
        .route(
            "/api/v1/receipts/{receipt_id}/submit-original",
            endpoint(Evidence(Deliver)),
        )
        .route(
            "/api/v1/receipts/{receipt_id}/confirm-original",
            endpoint(Evidence(Confirm)),
        )
        .route(
            "/api/v1/receipts/{receipt_id}/mismatch",
            endpoint(Evidence(Mismatch)),
        )
        .route(
            "/api/v1/receipts/{receipt_id}/exclude",
            endpoint(Evidence(Exclude)),
        )
        .route(
            "/api/v1/receipts/{receipt_id}/lost-report",
            endpoint(Evidence(Lost)),
        )
        .route(
            "/api/v1/binders",
            read(receipts::queue).merge(endpoint(Evidence(Bind))),
        )
        .route(
            "/api/v1/inspections",
            read(receipts::queue).merge(endpoint(Evidence(Sample))),
        )
        .route("/api/v1/inspections/result", endpoint(Evidence(Inspect)))
        .route(
            "/api/v1/expenses",
            read(expenses::list).merge(endpoint(SubmitExpense)),
        )
        .route(
            "/api/v1/documents/{document_id}/quotes/{quote_version}",
            read(expenses::quote),
        )
        .route("/api/v1/budgets", read(budgets::list))
        .route(
            "/api/v1/budget-lines/{budget_line_id}",
            read(budgets::detail),
        )
        .route("/api/v1/budgets/changes", endpoint(ProposeBudget))
        .route("/api/v1/settings", read(settings::list))
        .route("/api/v1/settings/changes", endpoint(ProposeSetting))
        .route("/ws", axum::routing::get(socket::open))
        .route("/api/v1/notifications", read(notifications::list))
        .route(
            "/api/v1/notifications/{notification_id}/read",
            axum::routing::patch(notifications::mark_read),
        )
        .route(
            "/api/v1/documents",
            read(documents::list).merge(endpoint(Create)),
        )
        .route(
            "/api/v1/documents/{document_id}",
            read(documents::detail).merge(endpoint(Edit)),
        )
        .route(
            "/api/v1/documents/{document_id}/precheck",
            axum::routing::post(documents::precheck),
        )
        .route("/api/v1/documents/{document_id}/revise", endpoint(Revise))
        .route("/api/v1/documents/{document_id}/submit", endpoint(Submit))
        .route("/api/v1/documents/{document_id}/approve", endpoint(Approve))
        .route("/api/v1/documents/{document_id}/reject", endpoint(Reject))
        .route(
            "/api/v1/documents/{document_id}/comments",
            endpoint(Comment),
        )
        .route(
            "/api/v1/documents/{document_id}/department",
            endpoint(Correct),
        )
        .route(
            "/api/v1/delegations",
            read(mandates::list).merge(endpoint(Appoint)),
        )
        .route(
            "/api/v1/delegations/{delegation_id}/consent",
            endpoint(Consent),
        )
        .route("/api/v1/delegations/{delegation_id}/end", endpoint(End))
}

fn input<T: DeserializeOwned>(body: Value) -> AuthResult<T> {
    serde_json::from_value(body).map_err(|_| INVALID)
}
fn stored<T: DeserializeOwned>(value: Value) -> AuthResult<T> {
    serde_json::from_value(value).map_err(|_| INTERNAL)
}

async fn execute(mut actor: Actor, request: Request, cmd: Command) -> AuthResult {
    if actor.member.archived
        || actor.member.role == Role::Auditor
        || (actor.member.role == Role::Admin) != matches!(cmd, Command::ProposeSetting)
    {
        return Err(DENIED);
    }
    let key = super::request_key(request.headers())?;
    let path = request.uri().path().to_owned();
    let Json(body) = tokio::time::timeout(
        std::time::Duration::from_secs(
            if matches!(
                cmd,
                Command::SubmitExpense | Command::Evidence(receipts::Action::Upload)
            ) {
                60
            } else {
                5
            },
        ),
        Json::<Value>::from_request(request, &()),
    )
    .await
    .map_err(|_| INVALID)?
    .map_err(|_| INVALID)?;
    let submission = replay::Submission::new(key, cmd, &path, &body)?;
    let (org, term, user) = (actor.org(), actor.term(), actor.user());
    Timeline::lock(&mut actor.tx, term).await?;
    if let Some(receipt) = submission.previous(&mut actor).await? {
        actor.tx.commit().await?;
        return Ok(Json(receipt));
    }
    let mut state = Timeline::load_locked(&mut actor.tx, org, term).await?;
    let receipt = match cmd {
        Command::CloseMonth => closing::propose(&mut actor, &state.book, body).await?,
        Command::OpenLedger => opening::propose(&mut actor, &state.book, body).await?,
        Command::ImportBank | Command::MatchBank => bank::change(&mut actor, cmd, body).await?,
        Command::Reverse => ledger::reverse(&mut actor, &state.book, body).await?,
        Command::Evidence(op) => receipts::change(&mut actor, &state.book, op, body).await?,
        Command::SubmitExpense => expenses::submit(&mut actor, &state.book, body).await?,
        Command::ProposeBudget => budgets::propose(&mut actor, &state.book, body).await?,
        Command::ProposeSetting => settings::propose(&mut actor, &state.book, body).await?,
        Command::Appoint | Command::Consent | Command::End => {
            mandates::change(&mut actor, &mut state, cmd, body).await?
        }
        _ => documents::change(&mut actor, &mut state.book, cmd, body).await?,
    };
    if matches!(
        cmd,
        Command::Submit
            | Command::Approve
            | Command::Reject
            | Command::Correct
            | Command::ProposeSetting
            | Command::ProposeBudget
            | Command::CloseMonth
            | Command::OpenLedger
            | Command::SubmitExpense
            | Command::Evidence(receipts::Action::Settle | receipts::Action::Lost)
    ) {
        state.refresh_notifications = true;
    }
    submission.save(&mut actor, &receipt).await?;
    state.save(&mut actor.tx, Some(user)).await?;
    actor.tx.commit().await?;
    Ok(Json(receipt))
}

pub(super) async fn audit(
    actor: &mut Actor,
    action: &str,
    kind: &str,
    id: Uuid,
    before: Option<Value>,
    after: &Value,
) -> AuthResult<()> {
    sqlx::query("INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id,before_state,after_state)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(actor.org()).bind(actor.term()).bind(actor.user()).bind(action).bind(kind)
        .bind(id).bind(before).bind(after).execute(&mut *actor.tx).await?;
    Ok(())
}

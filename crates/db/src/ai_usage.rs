//! Server-side AI metering. Each statement commits independently so a slow
//! provider never holds a database transaction or a pooled connection open.
use ai::{Call, Model, Outcome, RecordError, Task, UsageLog};
use async_trait::async_trait;
use core_types::{Money, OrgId, UserId};
use sqlx::PgPool;
use time::Date;
use uuid::Uuid;

#[derive(Clone)]
pub struct PgUsage {
    pool: PgPool,
}

#[async_trait]
impl UsageLog for PgUsage {
    async fn begin(&self, call: Call, task: Task, model: &Model) -> Result<(), RecordError> {
        if model.provider().route() != task.route() {
            return Err(RecordError::Denied);
        }
        // Authorize at dispatch, even if the client's membership was valid
        // when they opened the panel. A unique violation prevents any replay.
        let inserted = sqlx::query(
            "INSERT INTO ai_usage (id,org_id,term_id,created_by,task,provider,model)
             SELECT $1, m.org_id, m.term_id, m.user_id, $5, $6, $7
             FROM memberships m
             JOIN users u ON u.id=m.user_id AND u.org_id=m.org_id
             JOIN terms t ON t.id=m.term_id AND t.org_id=m.org_id
             WHERE m.org_id=$2 AND m.term_id=$3 AND m.user_id=$4
               AND m.revoked_at IS NULL AND u.disabled_at IS NULL AND t.closed_at IS NULL",
        )
        .bind(Uuid::from(call.id))
        .bind(Uuid::from(call.org))
        .bind(Uuid::from(call.term))
        .bind(Uuid::from(call.user))
        .bind(task.key())
        .bind(model.provider().key())
        .bind(model.name())
        .execute(&self.pool)
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(|e| e.is_unique_violation())
            {
                RecordError::Duplicate
            } else {
                RecordError::Storage
            }
        })?;
        if inserted.rows_affected() == 0 {
            return Err(RecordError::Denied);
        }
        Ok(())
    }

    async fn finish(&self, call: Call, outcome: Outcome) -> Result<(), RecordError> {
        let (state, usage) = match outcome {
            Outcome::Completed(u) => ("completed", Some(u)),
            Outcome::Failed(_) => ("failed", None),
            Outcome::Cancelled => ("cancelled", None),
        };
        // A membership can expire mid-stream. Settle only the original row,
        // without re-authorizing a new call or attributing it to a successor.
        let updated = sqlx::query(
            "UPDATE ai_usage SET state=$5, finished_at=clock_timestamp(),
                input_tokens=$6, output_tokens=$7, cost_won=$8,
                reserved_won=CASE WHEN $9 THEN 0 ELSE reserved_won END
             WHERE id=$1 AND org_id=$2 AND term_id=$3 AND created_by=$4 AND state='pending'",
        )
        .bind(Uuid::from(call.id))
        .bind(Uuid::from(call.org))
        .bind(Uuid::from(call.term))
        .bind(Uuid::from(call.user))
        .bind(state)
        .bind(usage.map(|u| i64::from(u.input_tokens)))
        .bind(usage.map(|u| i64::from(u.output_tokens)))
        .bind(usage.map(|u| u.cost.won()))
        .bind(matches!(
            outcome,
            Outcome::Failed(ai::ProviderError::Rejected)
        ))
        .execute(&self.pool)
        .await
        .map_err(|_| RecordError::Storage)?;
        if updated.rows_affected() == 0 {
            return Err(RecordError::NotPending);
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct MonthlyUsage {
    pub completed: i64,
    pub pending: i64,
    pub failed: i64,
    pub cancelled: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    #[sqlx(try_from = "i64")]
    pub known_cost: Money,
}

impl PgUsage {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Internal report across terms. Callers must authorize organization-wide
    /// reads. A request belongs to its start month in Korea, even after midnight.
    pub async fn cloud_month(
        &self,
        org: OrgId,
        user: Option<UserId>,
        day: Date,
    ) -> Result<MonthlyUsage, RecordError> {
        sqlx::query_as(
            "WITH m AS (SELECT date_trunc('month', $3::date::timestamp) AS first_day)
             SELECT count(*) FILTER (WHERE state='completed') AS completed,
                    count(*) FILTER (WHERE state='pending') AS pending,
                    count(*) FILTER (WHERE state='failed') AS failed,
                    count(*) FILTER (WHERE state='cancelled') AS cancelled,
                    coalesce(sum(input_tokens),0)::bigint AS input_tokens,
                    coalesce(sum(output_tokens),0)::bigint AS output_tokens,
                    coalesce(sum(cost_won),0)::bigint AS known_cost
             FROM ai_usage, m
             WHERE org_id=$1 AND ($2::uuid IS NULL OR created_by=$2)
               AND provider <> 'ollama'
               AND created_at >= (m.first_day AT TIME ZONE 'Asia/Seoul')
               AND created_at < ((m.first_day + interval '1 month') AT TIME ZONE 'Asia/Seoul')",
        )
        .bind(Uuid::from(org))
        .bind(user.map(Uuid::from))
        .bind(day)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| RecordError::Storage)
    }
}

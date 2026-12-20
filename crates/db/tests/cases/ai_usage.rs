//! Database checks use disposable schemas. No HTTP or AI service is involved.
#![allow(clippy::unwrap_used)]
use super::{Result, fixture, rejects};
use ai::{
    AiProvider, Call, Event, Message, Model, Outcome, Provider, ProviderError, RecordError,
    Request, Response, Task, Usage, UsageLog,
};
use async_trait::async_trait;
use core_types::{AiRequestId, Money};
use db::ai_usage::{MonthlyUsage, PgUsage};
use futures_util::{StreamExt, stream};
use sqlx::{Connection, PgConnection, PgPool, postgres::PgPoolOptions};
use std::sync::atomic::{AtomicUsize, Ordering};
use time::{Date, Month};
use tokio::sync::mpsc;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn usage_scope_amounts_and_final_state_are_enforced_in_sql() -> Result {
    let mut tx = fixture().await?;
    let start = |term, user| {
        format!(
            "INSERT INTO ai_usage(id,org_id,term_id,created_by,task,provider,model)
         SELECT uuidv7(),org_id,{term},{user},'find_rule','ollama','local:v1'
         FROM current_a WHERE member='1'"
        )
    };
    rejects(
        &mut tx,
        &start(
            "(SELECT term_id FROM sample WHERE org='B' LIMIT 1)",
            "user_id",
        ),
        "23503",
    )
    .await?;
    rejects(
        &mut tx,
        &start(
            "term_id",
            "(SELECT user_id FROM sample WHERE org='B' LIMIT 1)",
        ),
        "23503",
    )
    .await?;
    sqlx::query(&start("term_id", "user_id"))
        .execute(&mut *tx)
        .await?;
    for change in [
        "state='failed'",
        "state='failed',finished_at=now(),cost_won=0",
        "state='completed',finished_at=now(),input_tokens=1,output_tokens=2",
        "state='completed',finished_at=now(),input_tokens=1,output_tokens=2,cost_won=1",
        "state='completed',finished_at=now(),input_tokens=-1,output_tokens=2,cost_won=0",
        "state='completed',finished_at=now(),input_tokens=1,output_tokens=2,cost_won=-1",
        "state='cancelled',finished_at=now(),model='different'",
    ] {
        rejects(&mut tx, &format!("UPDATE ai_usage SET {change}"), "23514").await?;
    }
    sqlx::query("UPDATE ai_usage SET state='completed',finished_at=now(),input_tokens=1,output_tokens=2,cost_won=0")
        .execute(&mut *tx).await?;
    rejects(&mut tx, "UPDATE ai_usage SET output_tokens=3", "23514").await?;
    tx.rollback().await?;
    Ok(())
}

// An independent schema allows real pool commits, including concurrent starts.
async fn isolated(test: impl AsyncFnOnce(&PgPool, Call) -> Result) -> Result {
    let url = std::env::var("TEST_DATABASE_URL")?;
    let schema = format!("ai_{}", Uuid::now_v7().simple());
    let mut owner = PgConnection::connect(&url).await?;
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&mut owner)
        .await?;
    let path = format!("SET search_path TO {schema}");
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .after_connect(move |conn, _| {
            let path = path.clone();
            Box::pin(async move {
                sqlx::query(&path).execute(conn).await?;
                Ok(())
            })
        })
        .connect(&url)
        .await?;
    db::MIGRATOR.run(&pool).await?;
    sqlx::raw_sql(
        "
        INSERT INTO orgs(name) VALUES ('A'), ('B');
        INSERT INTO users(org_id,name,email,password_hash)
           SELECT id, n::text,n::text||'@example.test','$argon2id$fixture'
           FROM orgs CROSS JOIN generate_series(1,2) n;
        INSERT INTO terms(org_id,name,starts_on,ends_on)
           SELECT id,'term','2026-01-01','2026-12-31' FROM orgs;
        INSERT INTO memberships(org_id,term_id,user_id,role)
           SELECT t.org_id,t.id,u.id,'AUDITOR' FROM terms t JOIN users u ON u.org_id=t.org_id;
        CREATE VIEW actors AS SELECT o.name org,u.name member,m.org_id,m.user_id,m.term_id
          FROM memberships m JOIN users u ON u.id=m.user_id JOIN orgs o ON o.id=m.org_id;
    ",
    )
    .execute(&pool)
    .await?;
    let (o, t, u): (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT org_id,term_id,user_id FROM actors WHERE org='A' AND member='1'")
            .fetch_one(&pool)
            .await?;
    let call = Call {
        id: AiRequestId::generate(),
        org: o.try_into()?,
        term: t.try_into()?,
        user: u.try_into()?,
    };
    let result = test(&pool, call).await;
    pool.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&mut owner)
        .await?;
    result
}

struct Example {
    model: Model,
    calls: AtomicUsize,
}

#[async_trait]
impl AiProvider for Example {
    fn model(&self) -> &Model {
        &self.model
    }

    async fn stream(&self, _: Request) -> std::result::Result<Response<'_>, ProviderError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(stream::iter([
            Ok(Event::Text("private response".into())),
            Ok(Event::Finished(Usage {
                input_tokens: 12,
                output_tokens: 3,
                cost: Money::new(7).unwrap(),
            })),
        ])
        .boxed())
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn simultaneous_retries_make_one_call_and_never_store_conversation_text() -> Result {
    isolated(async |pool, call| {
        let log = PgUsage::new(pool.clone());
        let model = Example {
            model: Model::new(Provider::OpenAi, "example-v1").unwrap(),
            calls: AtomicUsize::new(0),
        };
        let request = || {
            Request::new(
                Task::Chat,
                vec![Message::User("private question".into())],
                64,
            )
            .unwrap()
        };
        let (tx, mut rx) = mpsc::channel(2);
        let (first, second) = tokio::join!(
            ai::run(&model, &log, call, request(), tx.clone()),
            ai::run(&model, &log, call, request(), tx),
        );
        assert!(matches!(
            (first, second),
            (Ok(_), Err(ai::Error::Begin(RecordError::Duplicate)))
                | (Err(ai::Error::Begin(RecordError::Duplicate)), Ok(_))
        ));
        assert_eq!(model.calls.load(Ordering::Relaxed), 1);
        assert_eq!(rx.recv().await.as_deref(), Some("private response"));
        assert!(rx.recv().await.is_none());
        let rows: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(a)::text FROM ai_usage a")
            .fetch_all(pool)
            .await?;
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].contains("private"));
        let row: serde_json::Value = serde_json::from_str(&rows[0])?;
        assert_eq!(row["state"], "completed");
        assert_eq!(row["task"], "chat");
        assert_eq!(row["cost_won"], 7);
        assert_eq!(row["input_tokens"], 12);
        assert_eq!(row["output_tokens"], 3);
        assert_eq!(
            log.finish(call, Outcome::Cancelled).await,
            Err(RecordError::NotPending)
        );
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn revocation_blocks_new_calls_but_keeps_original_attribution() -> Result {
    isolated(async |pool, call| {
        let log = PgUsage::new(pool.clone());
        let model = Model::new(Provider::Anthropic, "example").unwrap();
        let other: Uuid = sqlx::query_scalar("SELECT user_id FROM actors WHERE org='B' LIMIT 1")
            .fetch_one(pool)
            .await?;
        let foreign = Call {
            user: other.try_into()?,
            ..call
        };
        assert_eq!(
            log.begin(foreign, Task::Chat, &model).await,
            Err(RecordError::Denied)
        );
        assert_eq!(
            log.begin(call, Task::FindRule, &model).await,
            Err(RecordError::Denied)
        );
        log.begin(call, Task::Chat, &model).await.unwrap();
        assert_eq!(
            log.finish(foreign, Outcome::Cancelled).await,
            Err(RecordError::NotPending)
        );
        sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE user_id=$1")
            .bind(Uuid::from(call.user))
            .execute(pool)
            .await?;
        let retry = Call {
            id: AiRequestId::generate(),
            ..call
        };
        assert_eq!(
            log.begin(retry, Task::Chat, &model).await,
            Err(RecordError::Denied)
        );
        log.finish(call, Outcome::Cancelled).await.unwrap();
        let cancelled: bool = sqlx::query_scalar(
            "SELECT state='cancelled' AND cost_won IS NULL AND input_tokens IS NULL FROM ai_usage",
        )
        .fetch_one(pool)
        .await?;
        assert!(cancelled);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn monthly_totals_use_korean_time_and_separate_missing_reports_users_and_local_calls()
-> Result {
    isolated(async |pool, call| {
        sqlx::raw_sql(
            "
            INSERT INTO ai_usage(id,org_id,term_id,created_by,task,provider,model,
                                 created_at,finished_at,state,input_tokens,output_tokens,cost_won)
            SELECT uuidv7(),a.org_id,a.term_id,a.user_id,
                   CASE WHEN p='ollama' THEN 'quick_answer' ELSE 'chat' END,p,'example',
                   ts::timestamptz,CASE WHEN s<>'pending' THEN now() END,s,
                   CASE WHEN c IS NOT NULL THEN 21 END,CASE WHEN c IS NOT NULL THEN 8 END,c
            FROM actors a JOIN (VALUES
              ('A','1','2026-01-31 14:59:59+00','google','completed',1),
              ('A','1','2026-01-31 15:00:00+00','google','completed',2),
              ('A','1','2026-02-28 14:59:59+00','anthropic','completed',4),
              ('A','1','2026-02-28 15:00:00+00','openai','completed',8),
              ('A','1','2026-02-27 12:00:00+00','openai','failed',NULL),
              ('A','1','2026-02-27 12:00:00+00','openai','cancelled',NULL),
              ('A','1','2026-02-27 12:00:00+00','openai','pending',NULL),
              ('A','1','2026-02-27 12:00:00+00','ollama','completed',0),
              ('A','2','2026-02-27 12:00:00+00','google','completed',16),
              ('B','1','2026-02-27 12:00:00+00','google','completed',32)
            ) q(o,u,ts,p,s,c) ON a.org=q.o AND a.member=q.u;
        ",
        )
        .execute(pool)
        .await?;
        let log = PgUsage::new(pool.clone());
        let day = Date::from_calendar_date(2026, Month::February, 20)?;
        let mine = log
            .cloud_month(call.org, Some(call.user), day)
            .await
            .unwrap();
        assert_eq!(
            mine,
            MonthlyUsage {
                completed: 2,
                pending: 1,
                failed: 1,
                cancelled: 1,
                input_tokens: 42,
                output_tokens: 16,
                known_cost: Money::new(6)?
            }
        );
        let total = log.cloud_month(call.org, None, day).await.unwrap();
        assert_eq!((total.completed, total.known_cost.won()), (3, 22));
        Ok(())
    })
    .await
}

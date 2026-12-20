//! Tests use private schemas on a disposable database. Only the concurrent
//! commit test needs state visible across multiple connections.
use core_types::{Role, UserId};
use sqlx::{Connection, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn fixture() -> Result<Transaction<'static, Postgres>> {
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL")?).await?;
    let mut tx = pool.begin().await?;
    let schema = format!("test_{}", Uuid::now_v7().simple());
    sqlx::raw_sql(&format!(
        "CREATE SCHEMA {schema}; SET LOCAL search_path TO {schema}"
    ))
    .execute(&mut *tx)
    .await?;
    db::MIGRATOR.run(&mut *tx).await?;
    db::MIGRATOR.run(&mut *tx).await?;
    sqlx::raw_sql(
        "
        INSERT INTO orgs(name) VALUES ('A'), ('B');
        INSERT INTO terms(org_id, name, starts_on, ends_on)
          SELECT id, 'current', '2026-01-01', '2026-12-31' FROM orgs;
        INSERT INTO terms(org_id, name, starts_on, ends_on)
          SELECT id, 'next', '2027-01-01', '2027-12-31' FROM orgs WHERE name = 'A';
        INSERT INTO departments(org_id, term_id, name)
          SELECT org_id, id, '총무부' FROM terms;
        INSERT INTO users(org_id, name, email, password_hash)
          SELECT o.id, n::text, n::text || '@example.test', '$argon2id$fixture'
          FROM orgs o CROSS JOIN generate_series(1, 8) n;
        CREATE VIEW sample AS
          SELECT o.name AS org, t.name AS term, u.name AS member,
                 o.id AS org_id, t.id AS term_id, u.id AS user_id, d.id AS dept_id
            FROM orgs o JOIN users u ON u.org_id = o.id
            JOIN terms t ON t.org_id = o.id JOIN departments d ON d.term_id = t.id;
        CREATE VIEW current_a AS SELECT * FROM sample WHERE org = 'A' AND term = 'current';
    ",
    )
    .execute(&mut *tx)
    .await?;
    Ok(tx)
}

/// Roll back only the deliberately invalid statement, then keep testing the same data.
async fn rejects(conn: &mut PgConnection, statement: &str, code: &str) -> Result {
    let mut savepoint = conn.begin().await?;
    let err = sqlx::query(statement)
        .execute(&mut *savepoint)
        .await
        .err()
        .ok_or_else(|| format!("unexpected success: {statement}"))?;
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some(code),
        "{statement}: {err}"
    );
    savepoint.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn ids_accounts_and_sessions_are_scoped_to_their_org() -> Result {
    let mut tx = fixture().await?;
    let id: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(&mut *tx)
        .await?;
    UserId::try_from(id)?;
    rejects(
        &mut tx,
        "INSERT INTO orgs(id,name) VALUES (uuidv4(), 'invalid')",
        "23514",
    )
    .await?;
    rejects(
        &mut tx,
        "INSERT INTO users(org_id,name,email,password_hash)
        SELECT org_id,'duplicate',upper(email),password_hash FROM users LIMIT 1",
        "23505",
    )
    .await?;
    rejects(
        &mut tx,
        "INSERT INTO users(org_id,name,email,password_hash)
        SELECT id,'invalid','new@example.test','plain' FROM orgs LIMIT 1",
        "23514",
    )
    .await?;
    rejects(
        &mut tx,
        "INSERT INTO terms(org_id,name,starts_on,ends_on)
        SELECT id,'bad','2026-02-01','2026-01-01' FROM orgs LIMIT 1",
        "23514",
    )
    .await?;
    sqlx::query(
        "INSERT INTO sessions(org_id,user_id,token_hash,device_name)
        SELECT org_id,user_id,sha256('fixture'::bytea),'PC' FROM current_a WHERE member='1'",
    )
    .execute(&mut *tx)
    .await?;
    rejects(
        &mut tx,
        "UPDATE sessions SET token_hash = 'short'::bytea",
        "23514",
    )
    .await?;
    rejects(
        &mut tx,
        "UPDATE sessions SET user_id = (SELECT user_id FROM sample
        WHERE org='B' LIMIT 1)",
        "23503",
    )
    .await?;
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn memberships_cannot_mix_users_terms_or_organizations() -> Result {
    let mut tx = fixture().await?;
    sqlx::query(
        "INSERT INTO memberships(org_id,term_id,user_id,department_id,role)
        SELECT org_id,term_id,user_id,dept_id,'DEPT_LEAD' FROM current_a WHERE member='1'",
    )
    .execute(&mut *tx)
    .await?;
    for invalid in [
        "UPDATE memberships SET user_id = (SELECT user_id FROM sample WHERE org='B' LIMIT 1)",
        "UPDATE memberships SET created_by = (SELECT user_id FROM sample WHERE org='B' LIMIT 1)",
        "UPDATE memberships SET department_id = (SELECT dept_id FROM sample WHERE term='next' LIMIT 1)",
        "UPDATE memberships SET term_id = (SELECT term_id FROM sample WHERE org='B' LIMIT 1)",
    ] {
        rejects(&mut tx, invalid, "23503").await?;
    }
    rejects(
        &mut tx,
        "UPDATE memberships SET department_id = NULL",
        "23514",
    )
    .await?;
    rejects(&mut tx, "UPDATE memberships SET role = 'UNKNOWN'", "23514").await?;
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn officer_replacement_keeps_history_and_supports_two_treasurers() -> Result {
    let mut tx = fixture().await?;
    for (n, role) in [
        Role::President,
        Role::VicePresident,
        Role::Treasurer,
        Role::Treasurer,
        Role::DeptLead,
        Role::Auditor,
        Role::Admin,
    ]
    .into_iter()
    .enumerate()
    {
        let key = serde_json::to_value(role)?;
        let saved: String = sqlx::query_scalar(
            "INSERT INTO memberships(org_id,term_id,user_id,department_id,role)
            SELECT org_id,term_id,user_id,CASE WHEN $1 THEN dept_id END,$2 FROM current_a
            WHERE member=$3 RETURNING role",
        )
        .bind(matches!(role, Role::Treasurer | Role::DeptLead))
        .bind(key.as_str().ok_or("missing role key")?)
        .bind((n + 1).to_string())
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(saved, key);
    }
    let replace = "INSERT INTO memberships(org_id,term_id,user_id,role)
        SELECT org_id,term_id,user_id,'PRESIDENT' FROM current_a WHERE member='8'";
    rejects(&mut tx, replace, "23505").await?;
    rejects(
        &mut tx,
        "UPDATE memberships SET role='VICE_PRESIDENT' WHERE role='PRESIDENT'",
        "23505",
    )
    .await?;
    rejects(
        &mut tx,
        "INSERT INTO memberships(org_id,term_id,user_id,role)
        SELECT org_id,term_id,user_id,'ADMIN' FROM current_a WHERE member='1'",
        "23505",
    )
    .await?;
    sqlx::query("UPDATE memberships SET revoked_at = now() WHERE role='PRESIDENT'")
        .execute(&mut *tx)
        .await?;
    sqlx::query(replace).execute(&mut *tx).await?;
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(revoked_at)
        FROM memberships WHERE role='PRESIDENT'",
    )
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(counts, (2, 1));
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn audit_log_accepts_only_new_events() -> Result {
    let mut tx = fixture().await?;
    sqlx::query(
        "INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id)
        SELECT org_id,term_id,user_id,'LOGIN','user',user_id FROM current_a WHERE member='1'",
    )
    .execute(&mut *tx)
    .await?;
    for mutation in [
        "UPDATE audit_log SET action = 'LOGOUT'",
        "DELETE FROM audit_log",
        "TRUNCATE audit_log",
    ] {
        rejects(&mut tx, mutation, "42501").await?;
    }
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log")
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(actions, ["LOGIN"]);
    tx.rollback().await?;
    Ok(())
}

#[path = "cases/ai_usage.rs"]
mod ai_usage;

#[path = "cases/journal.rs"]
mod journal;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn audit_chain_is_per_org_and_detects_altered_history() -> Result {
    let mut tx = fixture().await?;
    sqlx::raw_sql(
        "
        INSERT INTO audit_log(org_id,term_id,created_by,action,target_type,target_id,after_state)
          SELECT org_id,term_id,user_id,'JOIN','user',user_id,jsonb_build_object('이름', member)
          FROM sample WHERE term = 'current' AND member IN ('1','2') ORDER BY member,org;
        SET LOCAL TIME ZONE 'Asia/Seoul';
    ",
    )
    .execute(&mut *tx)
    .await?;
    let seqs: Vec<i64> = sqlx::query_scalar("SELECT seq FROM audit_log ORDER BY org_id,seq")
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(seqs, [1, 2, 1, 2]);
    let valid: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT FROM audit_chain_errors)")
        .fetch_one(&mut *tx)
        .await?;
    assert!(valid);
    // Simulate a damaged backup in the private, rolled-back test schema only.
    sqlx::raw_sql(
        "
        ALTER TABLE audit_log DISABLE TRIGGER audit_append_only;
        UPDATE audit_log SET after_state = '{}' WHERE seq = 1 AND org_id IN
          (SELECT id FROM orgs WHERE name = 'A');
        UPDATE audit_log SET prev_hash = decode(repeat('00',32),'hex') WHERE seq = 2
          AND org_id IN (SELECT id FROM orgs WHERE name = 'B');
        ALTER TABLE audit_log ENABLE TRIGGER audit_append_only;
    ",
    )
    .execute(&mut *tx)
    .await?;
    let damaged: Vec<(String, i64)> = sqlx::query_as(
        "SELECT o.name,e.seq
        FROM audit_chain_errors e JOIN orgs o ON o.id=e.org_id ORDER BY o.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    assert_eq!(damaged, [("A".into(), 1), ("B".into(), 2)]);
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL (PostgreSQL 18)"]
async fn readiness_rejects_mismatched_history_without_repairing_it() -> Result {
    let mut tx = fixture().await?;
    assert!(db::migrations_match(&mut *tx).await?);
    for change in [
        "UPDATE _sqlx_migrations SET checksum = 'mismatch'::bytea",
        "UPDATE _sqlx_migrations SET success = false",
        "UPDATE _sqlx_migrations SET version = version + 1000",
        "DELETE FROM _sqlx_migrations",
    ] {
        let mut sp = tx.begin().await?;
        sqlx::query(change).execute(&mut *sp).await?;
        assert!(!db::migrations_match(&mut *sp).await?);
        assert!(!db::migrations_match(&mut *sp).await?);
        sp.rollback().await?;
    }
    tx.rollback().await?;
    Ok(())
}

//! Shared PostgreSQL schema for Council Hub.

pub mod ai_usage;
pub mod journal;

/// Embed the reviewed SQL in the executable, independent of the working directory.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Check the migration history without modifying the database or reading member data.
pub async fn migrations_match<'e>(
    executor: impl sqlx::PgExecutor<'e>,
) -> Result<bool, sqlx::Error> {
    let applied: Vec<(i64, bool, Vec<u8>)> =
        sqlx::query_as("SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version")
            .fetch_all(executor)
            .await?;
    let expected = MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| (m.version, true, m.checksum.as_ref()));
    Ok(expected.eq(applied
        .iter()
        .map(|(v, ok, hash)| (*v, *ok, hash.as_slice()))))
}

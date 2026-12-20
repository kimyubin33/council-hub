use sqlx::{Connection, PgConnection};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL을 설정하세요.")?;
    let mut conn = PgConnection::connect(&url).await?;
    db::MIGRATOR.run(&mut conn).await?;
    conn.close().await?;
    println!("학생회 데이터베이스가 최신 스키마와 일치합니다.");
    Ok(())
}

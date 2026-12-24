mod config;

use std::{error::Error, time::Duration};

use config::Config;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tracing_subscriber::{filter::Targets, fmt, prelude::*};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // Restrict output to our own events. Dependencies may log raw SQL or URLs.
    tracing_subscriber::registry()
        .with(
            fmt::layer()
                .json()
                .with_target(false)
                .with_writer(std::io::stderr)
                .with_filter(Targets::new().with_target("server", tracing::Level::INFO)),
        )
        .try_init()?;

    let config = Config::from_env()?;
    let pool = config.database.map(|options| {
        PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(2))
            .connect_lazy_with(options)
    });
    let mut args = std::env::args_os().skip(1);
    if let Some(command) = args.next() {
        if args.next().is_some() {
            return Err("추가 인수는 받지 않습니다.".into());
        }
        if command == "check-db" {
            let db = pool.as_ref().ok_or("DATABASE_URL이 필요합니다.")?;
            require_journal_access(db).await?;
            if !db::migrations_match(db)
                .await
                .map_err(|_| "DB 적용 이력을 읽을 수 없습니다.")?
            {
                return Err("DB 적용 이력과 서버 버전이 일치하지 않습니다.".into());
            }
            db.close().await;
            println!("장부 DB 권한과 마이그레이션 이력을 확인했습니다.");
            return Ok(());
        }
        if command == "issue-officer" || command == "officer-trial" {
            let db = pool.as_ref().ok_or("DATABASE_URL이 필요합니다.")?;
            if !db::migrations_match(db).await? {
                return Err("DB 마이그레이션이 필요합니다.".into());
            }
            let result = if command == "officer-trial" {
                if config.environment != "development" {
                    return Err("빈 개발용 DB에서만 준비할 수 있습니다.".into());
                }
                server::officer_trial(db).await
            } else {
                use std::io::Read;
                let mut input = String::new();
                std::io::stdin().take(8193).read_to_string(&mut input)?;
                if input.len() > 8192 {
                    return Err("입력이 너무 깁니다.".into());
                }
                server::issue_officer(db, input.trim_start_matches('\u{feff}')).await
            }
            .map_err(|e| e.0.message())?;
            db.close().await;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        if !(command == "seed"
            || command == "bootstrap-dev"
            || command == "seed-settings"
            || command == "seed-expenses")
        {
            return Err(
                "지원하는 명령은 check-db, seed, seed-settings, seed-expenses, bootstrap-dev, officer-trial, issue-officer입니다.".into(),
            );
        }
        if config.environment != "development" {
            return Err("시험 자료는 개발 환경에서만 생성할 수 있습니다.".into());
        }
        let db = pool.as_ref().ok_or("DATABASE_URL이 필요합니다.")?;
        let key = config.key.ok_or("COUNCIL_TOTP_KEY를 먼저 설정하세요.")?;
        let result = if command == "seed" {
            server::seed_dev(db, &key).await
        } else if command == "seed-expenses" {
            server::seed_expenses_dev(db, key).await
        } else if command == "seed-settings" {
            server::seed_settings_dev(db, &key).await
        } else {
            server::bootstrap_dev(db).await
        };
        db.close().await;
        let result = result.map_err(|e| match e.0 {
            core_types::ErrorCode::Conflict => "기존 조직이 있습니다. 빈 개발용 DB에서 실행하세요.",
            core_types::ErrorCode::ServiceUnavailable => {
                "시험 DB 연결과 마이그레이션 적용 여부를 확인하세요."
            }
            _ => e.0.message(),
        })?;
        // Only the operator receives the generated credentials. Never trace them.
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }
    if config.environment == "production" {
        require_journal_access(pool.as_ref().ok_or("DATABASE_URL이 필요합니다.")?).await?;
    }
    let listener = TcpListener::bind(config.bind).await?;
    tracing::info!(
        bind = %listener.local_addr()?,
        environment = config.environment,
        database_configured = pool.is_some(),
        auth_configured = pool.is_some() && config.key.is_some(),
        "server_started"
    );

    let files = server::storage::FileStore::from_env()?;
    let cleanup = files.clone();
    let cleaner = pool.clone().filter(|_| config.key.is_some()).map(|db| {
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(600));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if cleanup.sweep(&db).await.is_err() {
                    tracing::error!("file_cleanup_failed");
                }
            }
        })
    });
    let worker = pool.clone().filter(|_| config.key.is_some()).map(|db| {
        tokio::spawn(async move {
            // The first tick also catches work missed during downtime.
            let mut timer = tokio::time::interval(Duration::from_secs(60));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if server::sweep_notifications(&db).await.is_err() {
                    tracing::error!("notification_sweep_failed");
                }
                if server::sweep_minutes(&db).await.is_err() {
                    tracing::error!("minutes_sweep_failed");
                }
            }
        })
    });
    let mut app = server::router_with_ai(
        pool.clone(),
        config.key,
        files,
        server::cloud::Cloud::from_env(),
    );
    if let Some(google) = server::Google::from_env()? {
        app = app.layer(axum::Extension(google));
    }
    let push = if let Some(gateway) = server::push::Fcm::from_env()? {
        let db = pool
            .clone()
            .ok_or("푸시 수신 기기를 저장할 DB가 필요합니다.")?;
        app = app.layer(axum::Extension(server::push::Enabled));
        Some(tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(30));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if server::push::sweep(&db, &gateway).await.is_err() {
                    tracing::error!("push_sweep_failed");
                }
            }
        }))
    } else {
        None
    };
    let result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;
    if let Some(push) = push {
        push.abort();
        let _ = push.await;
    }
    if let Some(cleaner) = cleaner {
        cleaner.abort();
        let _ = cleaner.await;
    }
    if let Some(worker) = worker {
        worker.abort();
        let _ = worker.await;
    }
    if let Some(pool) = pool {
        pool.close().await;
    }
    result?;
    tracing::info!("server_stopped");
    Ok(())
}

async fn require_journal_access(db: &sqlx::PgPool) -> Result<(), &'static str> {
    if !db::journal::runtime_role_ok(db)
        .await
        .map_err(|_| "장부 DB 권한과 마이그레이션 적용 여부를 확인하세요.")?
    {
        return Err(
            "운영 서버에는 장부와 감사 기록을 조회·추가만 할 수 있는 별도 DB 계정이 필요합니다.",
        );
    }
    Ok(())
}

async fn shutdown_signal() {
    // Support Ctrl+C in a terminal and the platform's process termination signal.
    #[cfg(unix)]
    let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate());
    #[cfg(windows)]
    let terminate = tokio::signal::windows::ctrl_break();

    #[cfg(any(unix, windows))]
    if let Ok(mut signal) = terminate {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => (),
            _ = signal.recv() => (),
        }
        return;
    }
    if tokio::signal::ctrl_c().await.is_err() {
        tracing::error!("shutdown_signal_unavailable");
    }
}

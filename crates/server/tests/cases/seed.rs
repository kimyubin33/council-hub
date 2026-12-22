//! Seed the same schema used by the real API; never put credentials in a test failure.
use super::{Fixture, Result, now, text};
use core_types::ErrorCode;
use serde_json::{Value, json};
use server::{HttpError, TotpKey, bootstrap_dev, seed_dev};
use std::{collections::HashSet, process::Command};
use totp_rs::TOTP;

#[test]
fn seed_cli_refuses_production_missing_settings_and_extra_arguments() -> Result {
    for (env, database, key, extra, expected) in [
        ("production", true, true, false, "개발 환경"),
        ("development", false, true, false, "DATABASE_URL"),
        ("development", true, false, false, "COUNCIL_TOTP_KEY"),
        ("development", true, true, true, "추가 인수"),
    ] {
        for kind in ["seed", "seed-expenses"] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_server"));
            command
                .arg(kind)
                .env("COUNCIL_ENV", env)
                .env_remove("DATABASE_URL")
                .env_remove("COUNCIL_TOTP_KEY")
                .env_remove("COUNCIL_BIND");
            if database {
                command.env("DATABASE_URL", "postgresql://127.0.0.1:1/unreachable");
            }
            if key {
                command.env("COUNCIL_TOTP_KEY", "9f".repeat(32));
            }
            if extra {
                command.arg("--force");
            }
            let output = command.output()?;
            assert!(!output.status.success() && output.stdout.is_empty());
            let error = String::from_utf8(output.stderr)?;
            assert!(error.contains(expected));
            assert!(!error.contains("unreachable") && !error.contains(&"9f".repeat(32)));
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn one_complete_seed_survives_concurrency_and_all_ten_accounts_can_sign_in() -> Result {
    let f = Fixture::empty().await?;
    let key = TotpKey::from_hex(&"9f".repeat(32))?;
    let (first, second) = tokio::join!(seed_dev(&f.pool, &key), seed_dev(&f.pool, &key));
    let data = match (first, second) {
        (Ok(d), Err(HttpError(ErrorCode::Conflict)))
        | (Err(HttpError(ErrorCode::Conflict)), Ok(d)) => d,
        _ => panic!("exactly one seed must succeed"),
    };
    assert!(matches!(
        bootstrap_dev(&f.pool).await,
        Err(HttpError(ErrorCode::Conflict))
    ));
    let counts: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM orgs), (SELECT count(*) FROM terms),
         (SELECT count(*) FROM users), (SELECT count(*) FROM current_memberships),
         (SELECT count(*) FROM sessions), (SELECT count(*) FROM invites)",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(counts, (1, 1, 10, 10, 0, 0));
    let departments = data["departments"].as_array().unwrap();
    let rooms = data["rooms"].as_array().unwrap();
    let accounts = data["accounts"].as_array().unwrap();
    assert_eq!((departments.len(), rooms.len(), accounts.len()), (4, 7, 10));
    let mut passwords = HashSet::new();
    let mut factors = HashSet::new();
    for dept in departments {
        let leads: Vec<_> = accounts
            .iter()
            .filter(|u| u["department_id"] == dept["department_id"])
            .collect();
        assert_eq!(leads.len(), 2);
        let expected = if dept["name"] == "총무부" {
            "TREASURER"
        } else {
            "DEPT_LEAD"
        };
        assert!(leads.iter().all(|u| u["role"] == expected));
    }
    let term = text(&data["term_id"]);
    let pr = rooms.iter().find(|r| r["name"] == "홍보부").unwrap();
    for user in accounts {
        let password = text(&user["password"]);
        assert!(password.len() >= 10 && passwords.insert(password));
        assert!(text(&user["email"]).ends_with("@example.test"));
        let role = text(&user["role"]);
        let requires = matches!(role, "PRESIDENT" | "VICE_PRESIDENT" | "TREASURER");
        assert_eq!(user["totp_required"], requires);
        let mut login = f.login(user, "seed-test", password, 200).await;
        if requires {
            assert!(login["token"].is_null() && login["totp_required"] == true);
            let otp =
                TOTP::from_url(text(&user["otpauth_url"])).map_err(|_| "invalid OTP enrollment")?;
            assert!(factors.insert(otp.secret.clone()));
            login = f.confirm(&login, &otp.generate(now()), 200).await;
        } else {
            assert!(user["otpauth_url"].is_null());
        }
        let token = text(&login["token"]);
        let get = async |path: String| f.request("GET", &path, token, Value::Null, 200).await;
        let profile = get(format!("me?term_id={term}")).await;
        assert_eq!(profile["member"]["role"], role);
        assert_eq!(profile["member"]["user_id"], user["user_id"]);
        assert_eq!(profile["member"]["department_id"], user["department_id"]);
        let mut menus = vec!["settings", "rooms", "records", "reviews", "calendar", "ai"];
        let count = match role {
            "PRESIDENT" | "VICE_PRESIDENT" => 7,
            "TREASURER" => 4,
            "DEPT_LEAD" => 2,
            _ => panic!("unexpected seeded role"),
        };
        menus.extend(["finance", "rules"]);
        assert_eq!(profile["menus"], json!(menus));
        let allowed = get(format!("rooms?term_id={term}")).await;
        let visible = allowed["rooms"].as_array().unwrap();
        assert_eq!(visible.len(), count);
        for room in visible {
            let id = text(&room["id"]);
            if count < 7 && room["kind"] == "department" {
                assert_eq!(room["department_id"], user["department_id"]);
            }
            for resource in ["messages", "files"] {
                let response = get(format!("rooms/{id}/{resource}?term_id={term}")).await;
                assert_eq!(response[resource].as_array().unwrap().len(), 1);
            }
        }
        let records = get(format!("records?term_id={term}")).await;
        let records = records["records"].as_array().unwrap();
        assert_eq!(records.len(), 4);
        if user["email"] == "planning1@example.test" {
            let doc = records.iter().find(|r| r["kind"] == "document").unwrap();
            assert_eq!(doc["department"], "홍보부");
            let detail = get(format!("records/{}?term_id={term}", text(&doc["id"]))).await;
            assert_eq!(detail["actions"], json!(["read"]));
            assert!(detail["room_id"].is_null() && detail["body"].is_string());
            for resource in ["messages", "files"] {
                f.request(
                    "GET",
                    &format!("rooms/{}/{resource}?term_id={term}", text(&pr["id"])),
                    token,
                    Value::Null,
                    403,
                )
                .await;
            }
        }
        f.request("POST", "auth/logout", token, json!({}), 200)
            .await;
    }
    assert_eq!(factors.len(), 4);
    let audit: String = sqlx::query_scalar("SELECT json_agg(audit_log)::text FROM audit_log")
        .fetch_one(&f.pool)
        .await?;
    assert!(passwords.iter().all(|s| !audit.contains(*s)) && !audit.contains("otpauth"));
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn late_seed_failure_rolls_back_users_rooms_and_audit() -> Result {
    let f = Fixture::empty().await?;
    let key = TotpKey::from_hex(&"9f".repeat(32))?;
    sqlx::query("ALTER TABLE files ADD CONSTRAINT reject_seed CHECK (false)")
        .execute(&f.pool)
        .await?;
    assert!(matches!(
        seed_dev(&f.pool, &key).await,
        Err(HttpError(ErrorCode::InvalidInput))
    ));
    let count: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM orgs) + (SELECT count(*) FROM users)
          + (SELECT count(*) FROM rooms) + (SELECT count(*) FROM audit_log)",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(count, 0);
    bootstrap_dev(&f.pool).await.unwrap();
    assert!(matches!(
        seed_dev(&f.pool, &key).await,
        Err(HttpError(ErrorCode::Conflict))
    ));
    f.finish().await
}

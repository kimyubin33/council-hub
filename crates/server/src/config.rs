use std::{env, net::SocketAddr};

use server::TotpKey;
use sqlx::postgres::PgConnectOptions;

// Do not derive Debug on a configuration containing connection credentials.
pub(super) struct Config {
    pub bind: SocketAddr,
    pub environment: &'static str,
    pub database: Option<PgConnectOptions>,
    pub key: Option<TotpKey>,
}

impl Config {
    pub fn from_env() -> Result<Self, &'static str> {
        let read = |key| match env::var(key) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => Err("서버 환경 변수의 문자 인코딩을 확인하세요."),
        };
        Self::parse(
            read("COUNCIL_ENV")?.as_deref(),
            read("COUNCIL_BIND")?.as_deref(),
            read("DATABASE_URL")?.as_deref(),
            read("COUNCIL_TOTP_KEY")?.as_deref(),
        )
    }

    fn parse(
        environment: Option<&str>,
        bind: Option<&str>,
        url: Option<&str>,
        key: Option<&str>,
    ) -> Result<Self, &'static str> {
        let environment = match environment {
            None | Some("development") => "development",
            Some("production") => "production",
            _ => return Err("COUNCIL_ENV에 development 또는 production을 지정하세요."),
        };
        let bind = bind
            .unwrap_or("127.0.0.1:3000")
            .parse()
            .map_err(|_| "COUNCIL_BIND에 IP 주소와 포트를 지정하세요.")?;
        let database = match url {
            Some(value) => {
                let invalid = "DATABASE_URL에 유효한 PostgreSQL 연결 주소를 지정하세요.";
                let rest = value
                    .strip_prefix("postgresql://")
                    .or_else(|| value.strip_prefix("postgres://"))
                    .ok_or(invalid)?;
                if rest.is_empty() || value.chars().any(char::is_whitespace) {
                    return Err(invalid);
                }
                Some(value.parse().map_err(|_| invalid)?)
            }
            None if environment == "production" => {
                return Err("운영 환경에 DATABASE_URL이 필요합니다.");
            }
            None => None,
        };
        let key = key.map(TotpKey::from_hex).transpose()?;
        if environment == "production" && key.is_none() {
            return Err("운영 환경에 COUNCIL_TOTP_KEY가 필요합니다.");
        }
        Ok(Self {
            bind,
            environment,
            database,
            key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn development_defaults_to_localhost_and_allows_no_database() -> Result<(), &'static str> {
        let config = Config::parse(None, None, None, None)?;
        assert_eq!(config.bind.to_string(), "127.0.0.1:3000");
        assert_eq!(config.environment, "development");
        assert!(config.database.is_none());
        Ok(())
    }

    #[test]
    fn production_requires_database_and_accepts_an_explicit_bind() -> Result<(), &'static str> {
        let address = "postgresql://localhost/council";
        assert!(Config::parse(Some("production"), None, None, None).is_err());
        assert!(Config::parse(Some("production"), None, Some(address), None).is_err());
        assert!(Config::parse(None, None, None, Some("invalid-key")).is_err());
        let config = Config::parse(
            Some("production"),
            Some("[::1]:4001"),
            Some(address),
            Some(&"ab".repeat(32)),
        )?;
        assert_eq!(config.bind.to_string(), "[::1]:4001");
        assert!(config.database.is_some());
        Ok(())
    }

    #[test]
    fn invalid_config_never_echoes_the_database_address() {
        assert!(Config::parse(Some("prodution"), None, None, None).is_err());
        assert!(Config::parse(None, Some("invalid"), None, None).is_err());
        for url in [
            "",
            "postgres://",
            "mysql://localhost/example",
            "postgres://user:secret@localhost:noport/db",
        ] {
            let result = Config::parse(None, None, Some(url), None);
            assert_eq!(
                result.err(),
                Some("DATABASE_URL에 유효한 PostgreSQL 연결 주소를 지정하세요.")
            );
        }
    }
}

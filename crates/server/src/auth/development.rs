//! Operator-only fixtures for an empty development database. No HTTP routes.
mod expenses;
use core_types::Role;
pub use expenses::seed_expenses_dev;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use super::{AuthResult, CONFLICT, INTERNAL, TotpKey, UNAVAILABLE, audit, crypto};

#[derive(Serialize)]
pub(super) struct Department {
    name: &'static str,
    department_id: Uuid,
    #[serde(skip)]
    alias: &'static str,
    #[serde(skip)]
    role: Role,
}

pub(super) struct Council {
    pub org: Uuid,
    pub term: Uuid,
    pub departments: Vec<Department>,
}

// Both initialization commands take the same lock until their transaction commits.
// The term and department triggers create the common rooms and department rooms.
pub(super) async fn provision(db: &mut PgConnection) -> AuthResult<Council> {
    if !db::migrations_match(&mut *db)
        .await
        .map_err(|_| UNAVAILABLE)?
    {
        return Err(UNAVAILABLE);
    }
    sqlx::query("LOCK TABLE orgs IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *db)
        .await?;
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM orgs)")
        .fetch_one(&mut *db)
        .await?
    {
        return Err(CONFLICT);
    }
    let org = sqlx::query_scalar("INSERT INTO orgs(name) VALUES ('시험 학생회') RETURNING id")
        .fetch_one(&mut *db)
        .await?;
    let term = sqlx::query_scalar(
        "INSERT INTO terms(org_id,name,starts_on,ends_on)
         SELECT $1,'시험 임기',today,today+364
         FROM (SELECT (now() AT TIME ZONE 'Asia/Seoul')::date today) t RETURNING id",
    )
    .bind(org)
    .fetch_one(&mut *db)
    .await?;
    let mut departments = Vec::new();
    for (name, alias, role) in [
        ("총무부", "finance", Role::Treasurer),
        ("기획부", "planning", Role::DeptLead),
        ("홍보부", "pr", Role::DeptLead),
        ("체육부", "sports", Role::DeptLead),
    ] {
        let department_id = sqlx::query_scalar(
            "INSERT INTO departments(org_id,term_id,name) VALUES($1,$2,$3) RETURNING id",
        )
        .bind(org)
        .bind(term)
        .bind(name)
        .fetch_one(&mut *db)
        .await?;
        departments.push(Department {
            name,
            department_id,
            alias,
            role,
        });
    }
    Ok(Council {
        org,
        term,
        departments,
    })
}

struct Candidate {
    name: String,
    email: String,
    role: Role,
    department_id: Option<Uuid>,
}

impl Council {
    fn roster(&self) -> Vec<Candidate> {
        let mut people = Vec::new();
        for (alias, role) in [
            ("president", Role::President),
            ("vice", Role::VicePresident),
        ] {
            people.push(Candidate {
                name: format!("시험 {}", role.label()),
                email: format!("{alias}@example.test"),
                role,
                department_id: None,
            });
        }
        for dept in &self.departments {
            for n in 1..=2 {
                people.push(Candidate {
                    name: format!("시험 {}장 {n}", dept.name),
                    email: format!("{}{n}@example.test", dept.alias),
                    role: dept.role,
                    department_id: Some(dept.department_id),
                });
            }
        }
        people
    }

    // Synthetic accounts never impersonate invite approvals or create login sessions.
    async fn account(
        &self,
        db: &mut PgConnection,
        key: &TotpKey,
        person: Candidate,
    ) -> AuthResult<Value> {
        let user = Uuid::now_v7();
        let password = crypto::token()?;
        let hash = crypto::hash_password(password.clone()).await?;
        let (secret, uri) = if person.role.requires_totp() {
            let (secret, uri) = key.enroll(user, &person.email)?;
            (Some(secret), Some(uri))
        } else {
            (None, None)
        };
        // -1 denotes an enrolled authenticator with no time step consumed yet.
        let last_step = secret.as_ref().map(|_| -1_i64);
        sqlx::query(
            "INSERT INTO users(id,org_id,email,name,password_hash,privacy_consented_at,totp_secret,last_totp_step)
             VALUES ($1,$2,$3,$4,$5,now(),$6,$7)",
        )
        .bind(user)
        .bind(self.org)
        .bind(&person.email)
        .bind(&person.name)
        .bind(hash)
        .bind(secret)
        .bind(last_step)
        .execute(&mut *db)
        .await?;
        let role = json!(person.role);
        sqlx::query(
            "INSERT INTO memberships(org_id,term_id,user_id,role,department_id)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(self.org)
        .bind(self.term)
        .bind(user)
        .bind(role.as_str().ok_or(INTERNAL)?)
        .bind(person.department_id)
        .execute(&mut *db)
        .await?;
        audit(db, self.org, None, "DEV_ACCOUNT_SEEDED", "user", user).await?;
        Ok(json!({
            "org_id": self.org, "user_id": user, "name": person.name, "email": person.email,
            "role": role, "department_id": person.department_id,
            "password": password, "totp_required": uri.is_some(), "otpauth_url": uri
        }))
    }
}

#[derive(FromRow, Serialize)]
struct Room {
    id: Uuid,
    kind: String,
    name: String,
    department_id: Option<Uuid>,
}

/// Creates a complete, isolated fixture once. Only the CLI receives the credentials.
pub async fn seed_dev(pool: &PgPool, key: &TotpKey) -> AuthResult<Value> {
    seed(pool, key, false).await
}

/// Add a separate administrator only for the settings walkthrough.
pub async fn seed_settings_dev(pool: &PgPool, key: &TotpKey) -> AuthResult<Value> {
    seed(pool, key, true).await
}

async fn seed(pool: &PgPool, key: &TotpKey, with_admin: bool) -> AuthResult<Value> {
    let mut tx = pool.begin().await?;
    let council = provision(&mut tx).await?;
    let mut accounts = Vec::new();
    for person in council.roster() {
        accounts.push(council.account(&mut tx, key, person).await?);
    }
    if with_admin {
        let person = Candidate {
            name: "시험 관리자".into(),
            email: "admin@example.test".into(),
            role: Role::Admin,
            department_id: None,
        };
        accounts.push(council.account(&mut tx, key, person).await?);
    }
    let rooms: Vec<Room> = sqlx::query_as(
        "SELECT id,kind,name,department_id FROM rooms WHERE org_id=$1 AND term_id=$2 ORDER BY id",
    )
    .bind(council.org)
    .bind(council.term)
    .fetch_all(&mut *tx)
    .await?;
    let counts: (i64, i64, i64) = sqlx::query_as(include_str!("sample_rooms.sql"))
        .bind(council.org)
        .bind(council.term)
        .fetch_one(&mut *tx)
        .await?;
    if rooms.len() != 7 || counts != (7, 7, 4) {
        return Err(INTERNAL);
    }
    audit(
        &mut tx,
        council.org,
        None,
        "DEV_WORKSPACE_SEEDED",
        "term",
        council.term,
    )
    .await?;
    tx.commit().await?;
    Ok(json!({
        "org_id": council.org, "term_id": council.term, "departments": council.departments,
        "accounts": accounts, "rooms": rooms,
        "samples": {"messages": counts.0, "files": counts.1, "records": counts.2}
    }))
}

use super::*;
#[path = "ai.rs"]
mod ai_proxy;
const ADMIN: usize = 10;

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn a_late_conflict_or_role_revocation_rolls_back_the_second_signature() -> Result {
    let f = Fixture::managed().await?;
    let admin = f.sign_in(ADMIN).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let doc = f.propose(&admin, "lock_minutes", 20, 0).await;
    let approve = decision(&doc, "approve");
    let vote = json!({"target":doc["target"]});
    f.post(&approve, &chair, vote.clone(), 200).await;
    let previous = f.user(CHAIR).parse::<Uuid>()?;
    sqlx::query(
        "INSERT INTO document_conflicts(org_id,term_id,document_id,user_id,created_by)
        SELECT org_id,term_id,id,$1,created_by FROM documents WHERE id=$2",
    )
    .bind(previous)
    .bind(text(&doc["id"]).parse::<Uuid>()?)
    .execute(&f.pool)
    .await?;
    assert_eq!(f.policy(&chair).await["changes"], json!([]));
    f.post(&approve, &vice, vote.clone(), 409).await;
    sqlx::query("DELETE FROM document_conflicts WHERE user_id=$1")
        .bind(previous)
        .execute(&f.pool)
        .await?;
    sqlx::query("UPDATE memberships SET revoked_at=clock_timestamp() WHERE user_id=$1")
        .bind(previous)
        .execute(&f.pool)
        .await?;
    f.post(&approve, &vice, vote, 409).await;
    let policy = f.policy(&admin).await;
    assert_eq!(field(&policy, "lock_minutes")["current"], 15);
    assert_eq!(policy["changes"][0]["vice"], "Pending");
    assert_eq!(policy["changes"][0]["applied"], false);
    f.post(&decision(&doc,"reject"),&vice,json!({"target":doc["target"],"reason":"이전 결재자의 자격이 변경되어 다시 요청해 주세요."}),200).await;
    assert_eq!(
        field(&f.policy(&admin).await, "lock_minutes")["pending"],
        false
    );
    f.finish().await
}

impl Fixture {
    async fn managed() -> Result<Self> {
        let mut f = Self::empty().await?;
        f.seed = server::seed_settings_dev(&f.pool, &TotpKey::from_hex(&"9f".repeat(32))?)
            .await
            .unwrap();
        Ok(f)
    }
    async fn policy(&self, token: &str) -> Value {
        self.get(token, &self.collection("settings"), 200).await
    }
    async fn propose(&self, admin: &str, key: &str, value: i32, revision: i32) -> Value {
        self.post(&self.collection("settings/changes"),admin,
            json!({"key":key,"value":value,"revision":revision,"reason":"공용 PC 사용 후 계정 보호"}),200).await
    }
}
fn field(policy: &Value, key: &str) -> Value {
    policy["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == key)
        .unwrap()
        .clone()
}
fn decision(proposal: &Value, action: &str) -> String {
    format!("documents/{}/{action}", text(&proposal["id"]))
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn two_officers_apply_once_and_login_uses_the_new_limits() -> Result {
    let f = Fixture::managed().await?;
    let admin = f.sign_in(ADMIN).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let lead = f.sign_in(PLANNING).await;
    let path = f.collection("settings/changes");
    let body = json!({"key":"login_attempts","value":2,"revision":0,"reason":"공용 PC 계정 보호"});
    let (one, two) = tokio::join!(
        f.change("POST", &path, &admin, body.clone(), "one", 200),
        f.change("POST", &path, &admin, body.clone(), "one", 200)
    );
    assert_eq!(one, two);
    f.post(&path, &admin, body.clone(), 409).await;
    let approve = decision(&one, "approve");
    let vote = json!({"target":one["target"]});
    f.post(&approve, &admin, vote.clone(), 403).await;
    f.post(&approve, &lead, vote.clone(), 403).await;
    f.get(&admin, &format!("documents/{}", text(&one["id"])), 403)
        .await;
    let published = f
        .get(
            &lead,
            &format!("records/{}", text(&one["target"]["version"])),
            200,
        )
        .await;
    assert!(text(&published["body"]).contains("공용 PC 계정 보호"));
    assert_eq!(f.inbox(&chair).await["unread"], 1);
    f.post(&approve, &vice, vote.clone(), 200).await;
    let interim = f.policy(&admin).await;
    assert_eq!(field(&interim, "login_attempts")["current"], 5);
    assert_eq!(interim["changes"][0]["vice"], "Approved");
    assert!(
        sqlx::query(
            "INSERT INTO setting_applications(org_id,key,revision,version_id)
        SELECT org_id,key,1,version_id FROM setting_proposals"
        )
        .execute(&f.pool)
        .await
        .is_err()
    );
    for _ in 0..2 {
        f.change("POST", &approve, &chair, vote.clone(), "finish", 200)
            .await;
    }
    let current = f.policy(&admin).await;
    assert_eq!(field(&current, "login_attempts")["current"], 2);
    assert_eq!(field(&current, "login_attempts")["revision"], 1);
    assert_eq!(current["changes"][0]["applied"], true);
    assert_eq!(current["changes"].as_array().unwrap().len(), 1);
    f.post(&path, &admin, body, 409).await;
    let audit: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE action='SETTING_PROPOSED'),
        count(*) FILTER (WHERE action='SETTING_APPLIED' AND before_state->>'value'='5'
        AND after_state->>'value'='2') FROM audit_log",
    )
    .fetch_one(&f.pool)
    .await?;
    assert_eq!(audit, (1, 1));
    let lock = f.propose(&admin, "lock_minutes", 25, 0).await;
    for token in [&chair, &vice] {
        f.post(
            &decision(&lock, "approve"),
            token,
            json!({"target":lock["target"]}),
            200,
        )
        .await;
    }
    for _ in 0..2 {
        f.login(f.account(PR), "시험", "incorrect", 401).await;
    }
    let minutes: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM locked_until-clock_timestamp())::float8/60
        FROM users WHERE id=$1",
    )
    .bind(f.user(PR).parse::<Uuid>()?)
    .fetch_one(&f.pool)
    .await?;
    assert!((24.0..=25.0).contains(&minutes));
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn validation_rejection_and_delegation_never_change_policy() -> Result {
    let f = Fixture::managed().await?;
    let admin = f.sign_in(ADMIN).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let lead = f.sign_in(PLANNING).await;
    let path = f.collection("settings/changes");
    let body = json!({"key":"session_days","value":7,"revision":0,"reason":"공용 기기 이용"});
    f.get(&lead, &f.collection("settings"), 403).await;
    for user in [&chair, &vice, &lead] {
        f.post(&path, user, body.clone(), 403).await;
    }
    for (name, value) in [
        ("key", json!("reminder_days")),
        ("key", json!("consent_days")),
        ("key", json!("role")),
        ("approved", json!(true)),
        ("value", json!(0)),
        ("value", json!(30)),
        ("value", json!(366)),
        ("reason", json!(" ")),
    ] {
        let mut invalid = body.clone();
        invalid[name] = value;
        f.post(&path, &admin, invalid, 400).await;
    }
    let doc = f.post(&path, &admin, body.clone(), 200).await;
    let vote = json!({"target":doc["target"]});
    let mandate = f
        .post(
            &f.collection("delegations"),
            &chair,
            json!({
        "mode":"schedule","delegate":f.user(TREASURER),"ends_at":now()+600}),
            200,
        )
        .await;
    assert_eq!(f.policy(&admin).await["suspended"], true);
    f.post(&path, &admin, body.clone(), 403).await;
    f.post(&decision(&doc, "approve"), &vice, vote.clone(), 403)
        .await;
    let acting = f.sign_in(TREASURER).await;
    f.post(
        &decision(&doc, "approve"),
        &acting,
        json!({"target":doc["target"],"delegation_id":mandate["id"]}),
        403,
    )
    .await;
    f.post(
        &format!("delegations/{}/end", text(&mandate["id"])),
        &chair,
        json!({}),
        200,
    )
    .await;
    let reason = "공용 기기 사용 범위를 먼저 확인해 주세요.";
    f.post(
        &decision(&doc, "reject"),
        &chair,
        json!({"target":doc["target"],"reason":reason}),
        200,
    )
    .await;
    let policy = f.policy(&admin).await;
    assert_eq!(policy["changes"][0]["rejection"], reason);
    assert_eq!(field(&policy, "session_days")["current"], 30);
    let replacement = f.post(&path, &admin, body, 200).await;
    assert_ne!(doc["id"], replacement["id"]);
    sqlx::query("UPDATE terms SET closed_at=clock_timestamp()")
        .execute(&f.pool)
        .await?;
    f.post(
        &decision(&replacement, "approve"),
        &vice,
        json!({"target":replacement["target"]}),
        403,
    )
    .await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn shorter_expiry_revokes_idle_tokens_and_longer_expiry_never_revives_them() -> Result {
    let f = Fixture::managed().await?;
    let admin = f.sign_in(ADMIN).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let user = f.sign_in(PLANNING).await;
    sqlx::query("UPDATE sessions SET created_at=now()-interval '15 days',last_used_at=now()-interval '14 days'
        WHERE user_id=$1").bind(f.user(PLANNING).parse::<Uuid>()?).execute(&f.pool).await?;
    for (revision, days) in [(0, 7), (1, 60)] {
        let doc = f.propose(&admin, "session_days", days, revision).await;
        for token in [&chair, &vice] {
            f.post(
                &decision(&doc, "approve"),
                token,
                json!({"target":doc["target"]}),
                200,
            )
            .await;
        }
        assert_eq!(
            field(&f.policy(&admin).await, "session_days")["current"],
            days
        );
        f.get(&user, "sessions", 401).await;
    }
    f.finish().await
}

use super::*;
use ai::{AiProvider, Event, Message, Model, Provider, ProviderError, Response, Usage};
use async_trait::async_trait;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use core_types::Money;
use futures_util::{StreamExt, stream};
use server::{
    cloud::{Cloud, Rates},
    router_with_ai,
    storage::FileStore,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

struct Mock {
    model: Model,
    calls: AtomicUsize,
}
#[async_trait]
impl AiProvider for Mock {
    fn model(&self) -> &Model {
        &self.model
    }
    async fn stream(
        &self,
        request: ai::Request,
    ) -> std::result::Result<Response<'_>, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let Some(Message::User(question)) = request.messages().last() else {
            panic!("missing question")
        };
        match question.as_str() {
            "대기" => return Ok(stream::pending().boxed()),
            "거절" => return Err(ProviderError::Rejected),
            "끊김" => return Ok(stream::iter([Ok(Event::Text("일부".into()))]).boxed()),
            _ => assert_eq!(
                question,
                "학번 [개인정보] 연락처 [개인정보] 계좌 [개인정보]"
            ),
        }
        Ok(stream::iter([
            Ok(Event::Text("회".into())),
            Ok(Event::Text("의\n안내".into())),
            Ok(Event::Finished(Usage {
                input_tokens: 120,
                output_tokens: 50,
                cost: Money::new(1).unwrap(),
            })),
        ])
        .boxed())
    }
}

fn attach(f: &mut Fixture) -> Arc<Mock> {
    let fake = Arc::new(Mock {
        model: Model::new(Provider::OpenAi, "example").unwrap(),
        calls: AtomicUsize::new(0),
    });
    let price = Money::new(1).unwrap();
    let cloud = Cloud::single(fake.clone(), Rates::new(price, price).unwrap());
    f.app = router_with_ai(
        Some(f.pool.clone()),
        Some(TotpKey::from_hex(&"9f".repeat(32)).unwrap()),
        FileStore::memory(),
        cloud,
    );
    fake
}

fn ask(prompt: &str) -> Value {
    json!({"provider":"openai","messages":[{"role":"user","text":prompt}]})
}

async fn send(f: &Fixture, token: &str, id: Uuid, question: &str) -> axum::response::Response {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/{}", f.collection("ai/chat")))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("idempotency-key", id.to_string())
        .body(Body::from(ask(question).to_string()))
        .unwrap();
    f.app.clone().oneshot(req).await.unwrap()
}

async fn transcript(response: axum::response::Response) -> String {
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let data = to_bytes(response.into_body(), 8192).await.unwrap();
    String::from_utf8(data.to_vec()).unwrap()
}

async fn enable(f: &Fixture) -> (String, String, String) {
    let admin = f.sign_in(ADMIN).await;
    let chair = f.sign_in(CHAIR).await;
    let vice = f.sign_in(VICE).await;
    let doc = f.propose(&admin, "ai_cloud_enabled", 1, 0).await;
    let approve = decision(&doc, "approve");
    let vote = json!({"target":doc["target"]});
    f.post(&approve, &chair, vote.clone(), 200).await;
    assert_eq!(
        f.get(&chair, &f.collection("ai/usage"), 200).await["enabled"],
        false
    );
    f.post(&approve, &vice, vote, 200).await;
    (admin, chair, vice)
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn authenticated_cloud_requires_joint_activation_and_a_valid_cloud_task() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let lead = f.sign_in(PLANNING).await;
    let usage = f.collection("ai/usage");
    let path = f.collection("ai/chat");
    f.get("", &usage, 401).await;
    f.post(&path, "", ask("대기"), 401).await;
    let limits = f.get(&lead, &usage, 200).await;
    assert_eq!(limits["enabled"], false);
    assert_eq!(limits["personal"]["limit_won"], 6000);
    assert_eq!(limits["organisation"]["limit_won"], 30000);
    assert_eq!(
        f.post(&path, &lead, ask("대기"), 503).await["error"]["code"],
        "AI_DISABLED"
    );
    let (admin, chair, vice) = enable(&f).await;
    f.get(&admin, &usage, 403).await;
    f.post(&path, &admin, ask("대기"), 403).await;
    f.request("POST", &path, &lead, ask("대기"), 400).await;
    let mut local = ask("대기");
    local["task"] = json!("find_rule");
    f.post(&path, &lead, local, 400).await;
    let mut malicious = ask("대기");
    malicious["messages"][0]["role"] = json!("system");
    f.post(&path, &lead, malicious, 400).await;
    let mut override_url = ask("대기");
    override_url["url"] = json!("https://example.invalid");
    f.post(&path, &lead, override_url, 400).await;
    let mut disabled = ask("대기");
    disabled["provider"] = json!("google");
    f.post(&path, &lead, disabled, 503).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    let allowed = f.get(&lead, &usage, 200).await;
    assert_eq!(
        allowed["models"],
        json!([{"provider":"openai","model":"example"}])
    );
    let proposal = f.propose(&admin, "ai_monthly_won", 40000, 0).await;
    for (token, limit) in [(&chair, 30000), (&vice, 40000)] {
        f.post(
            &decision(&proposal, "approve"),
            token,
            json!({"target":proposal["target"]}),
            200,
        )
        .await;
        assert_eq!(
            f.get(&lead, &usage, 200).await["organisation"]["limit_won"],
            limit
        );
    }
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn output_is_streamed_and_billed_once_without_storing_the_question() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (_, chair, _) = enable(&f).await;
    let lead = f.sign_in(PLANNING).await;
    let id = Uuid::now_v7();
    let s = transcript(
        send(
            &f,
            &lead,
            id,
            "학번 202699999 연락처 010-0000-0000 계좌 123-4567-8910",
        )
        .await,
    )
    .await;
    assert_eq!(s.matches("event: delta").count(), 2);
    assert!(s.contains("event: done") && s.contains(r#""cost_won":1"#));
    assert_eq!(send(&f, &lead, id, "대기").await.status(), 409);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    let usage = f.collection("ai/usage");
    let mine = f.get(&lead, &usage, 200).await;
    assert_eq!(mine["personal"]["spent_won"], 1);
    assert_eq!(mine["personal"]["held_won"], 0);
    assert_eq!(mine["input_tokens"], 120);
    assert_eq!(mine["output_tokens"], 50);
    let other = f.get(&chair, &usage, 200).await;
    assert_eq!(other["personal"]["spent_won"], 0);
    assert_eq!(other["organisation"]["spent_won"], 1);
    let row: String = sqlx::query_scalar("SELECT to_jsonb(a)::text FROM ai_usage a")
        .fetch_one(&f.pool)
        .await?;
    assert!(!row.contains("202699999") && !row.contains("안내"));
    for (prompt, code, held) in [("거절", "AI_REJECTED", 0), ("끊김", "AI_INTERRUPTED", 1)] {
        let stream = transcript(send(&f, &lead, Uuid::now_v7(), prompt).await).await;
        assert!(stream.contains(code) && !stream.contains("event: done"));
        assert_eq!(
            f.get(&lead, &usage, 200).await["personal"]["held_won"],
            held
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM journal_entries")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    f.finish().await
}

async fn spent(f: &Fixture, index: usize, won: i64) -> Result {
    sqlx::query("INSERT INTO ai_usage(id,org_id,term_id,created_by,task,provider,model,state,finished_at,input_tokens,output_tokens,cost_won)
        SELECT uuidv7(),org_id,term_id,user_id,'chat','openai','example','completed',now(),1,1,$2
        FROM memberships WHERE user_id=$1 AND revoked_at IS NULL")
        .bind(f.user(index).parse::<Uuid>()?).bind(won).execute(&f.pool).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn concurrent_reservations_respect_both_caps_and_notify_only_officers_and_finance() -> Result
{
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (_, chair, vice) = enable(&f).await;
    let lead = f.sign_in(PLANNING).await;
    let cash = f.sign_in(TREASURER).await;
    spent(&f, PLANNING, 5999).await?;
    let (first, second) = tokio::join!(
        send(&f, &lead, Uuid::now_v7(), "대기"),
        send(&f, &lead, Uuid::now_v7(), "대기")
    );
    let (pending, denied) = if first.status() == 200 {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(pending.status(), 200);
    assert_eq!(denied.status(), 429);
    assert!(
        String::from_utf8(to_bytes(denied.into_body(), 4096).await?.to_vec())?
            .contains("AI_PERSONAL_LIMIT")
    );
    assert_eq!(
        f.get(&lead, &f.collection("ai/usage"), 200).await["personal"]["remaining_won"],
        0
    );
    spent(&f, VICE, 18001).await?;
    for token in [&chair, &vice, &cash, &lead] {
        let data = f.get(token, &f.collection("hub"), 200).await;
        let warnings: Vec<_> = data["notices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["kind"] == "ai")
            .collect();
        assert_eq!(warnings.len(), if token == &lead { 0 } else { 2 });
        if token == &chair {
            f.request(
                "PUT",
                &f.collection("hub/read"),
                token,
                json!({"key":warnings[0]["key"]}),
                200,
            )
            .await;
        }
    }
    spent(&f, PR, 5999).await?;
    let result = f
        .post(&f.collection("ai/chat"), &cash, ask("대기"), 429)
        .await;
    assert_eq!(result["error"]["code"], "AI_MONTHLY_LIMIT");
    drop(pending);
    for _ in 0..100 {
        if sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM ai_usage WHERE state='cancelled')",
        )
        .fetch_one(&f.pool)
        .await?
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ai_usage WHERE state='cancelled'")
            .fetch_one(&f.pool)
            .await?,
        1
    );
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    f.get(&lead, &f.collection("hub"), 200).await;
    f.finish().await
}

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
            q if matches!(
                request.task(),
                ai::Task::DraftMinutes | ai::Task::InterpretRules
            ) =>
            {
                let answer = if request.task() == ai::Task::DraftMinutes {
                    let doc: Value = serde_json::from_str(q).unwrap();
                    assert!(q.contains("운동장 예약") && q.contains("[개인정보]"));
                    for private in [
                        "정정 전",
                        "회의 밖",
                        "010-1234",
                        "named",
                        "excluded",
                        "voted",
                    ] {
                        assert!(!q.contains(private));
                    }
                    assert_eq!(doc["polls"][0]["title"], "운동장 사용");
                    json!({"notes":[{"agenda":1,"discussion":"운동장 사용 논의","decision":"예약하기로 함"}],
                      "tasks":[{"title":"운동장 예약","owner":doc["speech"][0]["speaker"],"statement":1}]})
                } else {
                    assert!(q.contains("긴급 조치") && !q.contains("010-1234"));
                    let index = if q.contains("범위밖") { 99 } else { 1 };
                    json!({"answer":"긴급한 상황인지 먼저 확인하세요.","citations":[index]})
                };
                return Ok(stream::iter([
                    Ok(Event::Text(answer.to_string())),
                    Ok(Event::Finished(Usage {
                        input_tokens: 120,
                        output_tokens: 50,
                        cost: Money::new(1).unwrap(),
                    })),
                ])
                .boxed());
            }
            q if q.starts_with("대상 ") => {
                let Some(Message::System(rules)) = request.messages().first() else {
                    panic!("missing figures")
                };
                assert!(rules.contains("예산액: 100,000원") && rules.contains("집행액: 0원"));
                assert!(
                    q.contains("준비물") && !q.contains("010-1234") && q.contains("[개인정보]")
                );
                let last = if q.contains("오류") {
                    "001원"
                } else {
                    "000원"
                };
                return Ok(stream::iter([
                    Ok(Event::Text("예산액: 100,000원\n잔액: 100,".into())),
                    Ok(Event::Text(last.into())),
                    Ok(Event::Finished(Usage {
                        input_tokens: 120,
                        output_tokens: 50,
                        cost: Money::new(1).unwrap(),
                    })),
                ])
                .boxed());
            }
            q if q.contains("사전 점검 의견") => {
                assert!(q.contains("[개인정보]") && !q.contains("010-1234"));
                if q.contains("지출 결의서") {
                    assert!(q.contains("준비물") && q.contains("생수") && !q.contains("100000"));
                } else {
                    assert!(
                        q.contains("기획부") && q.contains("행사 초안") && q.contains("체육관")
                    );
                    assert!(!q.contains("비공개초안"));
                }
                return Ok(stream::iter([
                    Ok(Event::Text(
                        json!({"missing":"시간","attachments":"약도","budget":"항목 확인"})
                            .to_string(),
                    )),
                    Ok(Event::Finished(Usage {
                        input_tokens: 120,
                        output_tokens: 50,
                        cost: Money::new(1).unwrap(),
                    })),
                ])
                .boxed());
            }
            q if q.contains("방 준비 요약") => {
                assert!(q.contains("투표 준비") && q.contains("[개인정보]"));
                assert!(
                    q.contains("학과 행사 계획안") && q.contains("공유.txt") && q.contains("abc")
                );
                assert!(
                    !q.contains("010-1234")
                        && !q.contains("다른방비공개")
                        && !q.contains("비공개초안")
                );
            }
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

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn room_panel_reauthorizes_and_limits_sources_before_inference() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (admin, _, _) = enable(&f).await;
    let lead = f.sign_in(PLANNING).await;
    let pr = f.sign_in(PR).await;
    let room = f.room("기획부").await?;
    let other = f.room("홍보부").await?;
    let path = format!("rooms/{room}/ai");
    let usage = format!("{path}/usage");
    let context = format!("{path}/context");
    let cloud = format!("{path}/chat");
    let ask = json!({"task":"chat","provider":"openai","question":"방 준비 요약"});
    let quick = json!({"task":"quick_answer"});
    assert!(
        f.get(&lead, &f.collection("me"), 200).await["menus"]
            .as_array()
            .unwrap()
            .contains(&json!("ai"))
    );
    assert_eq!(f.get(&lead, &usage, 200).await["local_ai"], false);
    f.post(&context, &lead, quick.clone(), 503).await;
    f.post(
        &format!("rooms/{other}/messages"),
        &pr,
        json!({"body":"다른방비공개"}),
        200,
    )
    .await;
    f.post(
        &format!("rooms/{room}/messages"),
        &lead,
        json!({"body":"투표 준비 010-1234-5678"}),
        200,
    )
    .await;
    f.submit_plan(&lead).await;
    f.post(&f.collection("documents"),&lead,json!({"kind":"plan","draft":{"title":"비공개초안","body":"작성 중","department_id":f.department(1)}}),200).await;
    f.post(
        &format!("rooms/{room}/files"),
        &lead,
        json!({"name":"공유.txt","data":"YWJj"}),
        200,
    )
    .await;
    let options = f
        .get(&lead, &format!("rooms/{room}/chat-options"), 200)
        .await;
    let record = text(&options["documents"][0]["id"]);
    // Article 29 still permits the other lead to read this published version.
    f.get(&pr, &format!("records/{record}"), 200).await;
    for token in [&pr, &admin] {
        f.get(token, &usage, 403).await;
        f.post(&context, token, quick.clone(), 403).await;
        f.post(&cloud, token, ask.clone(), 403).await;
    }
    f.post(
        &format!("{cloud}?term_id={}", Uuid::now_v7()),
        &lead,
        ask.clone(),
        404,
    )
    .await;
    let mut injected = ask.clone();
    injected["sources"] = json!([{"room_id":other}]);
    f.post(&cloud, &lead, injected, 400).await;
    let mut wrong = ask.clone();
    wrong["task"] = json!("quick_answer");
    f.post(&cloud, &lead, wrong, 400).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    sqlx::query(
        "INSERT INTO user_preferences (user_id,settings) VALUES($1,'{\"local_ai\":true}')
        ON CONFLICT(user_id) DO UPDATE SET settings=EXCLUDED.settings",
    )
    .bind(f.user(PLANNING).parse::<Uuid>()?)
    .execute(&f.pool)
    .await?;
    f.post(&context, &lead, json!({"task":"chat"}), 400).await;
    f.post(
        &context,
        &lead,
        json!({"task":"quick_answer","messages":[]}),
        400,
    )
    .await;
    let local = f.post(&context, &lead, quick.clone(), 200).await;
    assert!(text(&local["context"]).contains("투표 준비"));
    assert!(text(&local["context"]).contains("abc"));
    assert!(!local.to_string().contains("010-1234"));
    assert!(!local.to_string().contains("다른방비공개"));
    assert!(!local.to_string().contains("비공개초안"));
    let summary = f
        .post(&context, &lead, json!({"task":"summarize"}), 200)
        .await;
    assert!(
        summary["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["kind"] == "chat")
    );
    let proof = f
        .post(&context, &lead, json!({"task":"proofread"}), 200)
        .await;
    assert_eq!(proof["sources"], json!([]));
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/{}", f.collection(&cloud)))
        .header("authorization", format!("Bearer {lead}"))
        .header("content-type", "application/json")
        .header("idempotency-key", Uuid::now_v7().to_string())
        .body(Body::from(ask.to_string()))?;
    let s = transcript(f.app.clone().oneshot(req).await?).await;
    assert!(s.contains("event: done") && s.contains(record) && s.contains("공유.txt"));
    assert!(!s.contains("010-1234") && !s.contains("다른방비공개"));
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    sqlx::query("UPDATE memberships SET revoked_at=now() WHERE user_id=$1")
        .bind(f.user(PLANNING).parse::<Uuid>()?)
        .execute(&f.pool)
        .await?;
    // Revoking this user's last active mandate invalidates the session.
    f.get(&lead, &usage, 401).await;
    f.post(&context, &lead, quick, 401).await;
    f.post(&cloud, &lead, ask, 401).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    f.finish().await
}

async fn review(f: &Fixture, token: &str, body: &Value) -> Result {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/{}", f.collection("ai/precheck")))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("idempotency-key", Uuid::now_v7().to_string())
        .body(Body::from(body.to_string()))?;
    let s = transcript(f.app.clone().oneshot(req).await?).await;
    assert!(s.contains("약도") && s.contains("event: done"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn review_only_the_authors_current_complete_draft_without_submitting_it() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let path = f.collection("ai/precheck");
    let subject = |id: &Value, revision: i64| json!({"provider":"openai","subject":{"kind":"document","id":id,"revision":revision}});
    let incomplete=f.post(&f.collection("documents"),&lead,json!({"kind":"plan","draft":{"department_id":f.department(1),"title":"비공개초안","body":""}}),200).await;
    let doc=f.post(&f.collection("documents"),&lead,json!({"kind":"plan","draft":{"department_id":f.department(1),"title":"행사 초안","body":"체육관 010-1234-5678"}}),200).await;
    let id = &doc["id"];
    let body = subject(id, 1);
    f.post(&path, &lead, body.clone(), 503).await;
    let (admin, _, _) = enable(&f).await;
    for who in [&other, &admin] {
        f.post(&path, who, body.clone(), 403).await;
    }
    f.post(&path, &lead, subject(&incomplete["id"], 1), 409)
        .await;
    f.post(&path, &lead, subject(id, 2), 409).await;
    let mut forged = body.clone();
    forged["subject"]["body"] = json!("비공개초안");
    f.post(&path, &lead, forged, 400).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    review(&f, &lead, &body).await?;
    let doc = format!("documents/{}", text(id));
    let check = f
        .post(&format!("{doc}/precheck"), &lead, json!({}), 200)
        .await;
    assert_eq!(check, json!({"revision":1,"ready":true,"missing":[]}));
    f.post(&format!("{doc}/submit"), &lead, json!({"revision":1}), 200)
        .await;
    f.post(&path, &lead, body, 409).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn expense_advice_is_department_scoped_and_leaves_balances_intact() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (_, chair, vice) = enable(&f).await;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let doc = f
        .post(
            &f.collection("budgets/changes"),
            &lead,
            json!({
        "semester":1,"revision":0,"reason":"행사 준비","lines":[
        {"department_id":f.department(1),"name":"준비물","amount":"100000"}]}),
            200,
        )
        .await;
    for reviewer in [&chair, &vice] {
        f.post(
            &format!("documents/{}/approve", text(&doc["id"])),
            reviewer,
            json!({"target":doc["target"]}),
            200,
        )
        .await;
    }
    let expenses = f.collection("expenses");
    let before = f.get(&lead, &expenses, 200).await;
    let path = f.collection("ai/precheck");
    let body = json!({"provider":"openai","subject":{"kind":"expense","title":"행사 물품",
        "purpose":"행사 진행 010-1234-5678","planned_on":"2026-05-20","budget_line_id":before["lines"][0]["id"],
        "item_names":["생수"],"has_quote":true}});
    f.post(&path, &other, body.clone(), 404).await;
    let mut extra = body.clone();
    extra["subject"]["unit_price"] = json!("100000");
    f.post(&path, &lead, extra, 400).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    review(&f, &lead, &body).await?;
    assert_eq!(f.get(&lead, &expenses, 200).await, before);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn financial_answers_are_bound_to_the_selected_row_and_hide_the_entire_mismatch() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (admin, chair, vice) = enable(&f).await;
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let doc = f
        .post(
            &f.collection("budgets/changes"),
            &lead,
            json!({
        "semester":1,"revision":0,"reason":"행사 준비","lines":[
        {"department_id":f.department(1),"name":"준비물","amount":"100000"}]}),
            200,
        )
        .await;
    for reviewer in [&chair, &vice] {
        f.post(
            &format!("documents/{}/approve", text(&doc["id"])),
            reviewer,
            json!({"target":doc["target"]}),
            200,
        )
        .await;
    }
    let before = f.get(&lead, &f.collection("expenses"), 200).await;
    let source = json!({"kind":"budget","id":before["lines"][0]["id"]});
    let path = f.collection("ai/finance");
    let figures = f.collection("ai/figures");
    let ask = json!({"provider":"openai","source":source,"question":"준비물 010-1234-5678"});
    let current = f.post(&figures, &lead, source.clone(), 200).await;
    f.post(&figures, &other, source.clone(), 404).await;
    f.post(&path, &other, ask.clone(), 404).await;
    f.post(&path, &admin, ask.clone(), 403).await;
    let mut forged = ask.clone();
    forged["source"]["won"] = json!("100001");
    f.post(&path, &lead, forged, 400).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    let reply = f.post(&path, &lead, ask.clone(), 200).await;
    assert_eq!(reply["sheet"], current);
    assert_eq!(reply["text"], "예산액: 100,000원\n잔액: 100,000원");
    let mut bad = ask;
    bad["question"] = json!("오류 010-1234-5678");
    let error = f.post(&path, &lead, bad, 422).await;
    assert_eq!(error["error"]["code"], "AI_AMOUNT_UNVERIFIED");
    assert!(!error.to_string().contains("100,") && error.get("text").is_none());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
    assert_eq!(f.get(&lead, &f.collection("expenses"), 200).await, before);
    assert_eq!(
        f.get(&lead, &f.collection("ai/usage"), 200).await["personal"]["spent_won"],
        2
    );
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn rule_questions_use_only_selected_articles_and_reject_invented_citations() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (admin, chair, _) = enable(&f).await;
    let path = f.collection("ai/interpret");
    for task in ["interpret_rules", "draft_minutes"] {
        let mut unbound = ask("근거 없는 요청");
        unbound["task"] = json!(task);
        f.post(&f.collection("ai/chat"), &chair, unbound, 400).await;
    }
    let ask = |question: &str| json!({"provider":"openai","question":question});
    let question = ask("긴급 조치로 처리할 수 있나요? 연락처 010-1234-5678");
    f.post(&path, &admin, question.clone(), 403).await;
    f.post(&path, &chair, ask("zxqvzz_미등록용어"), 422).await;
    f.post(&path, &chair, ask("세칙 제999조 긴급 조치"), 422)
        .await;
    let mut bad = question.clone();
    bad["articles"] = json!(["임의 조항"]);
    f.post(&path, &chair, bad, 400).await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    let out = f.post(&path, &chair, question, 200).await;
    assert!(text(&out["citations"][0]["title"]).contains("긴급 조치"));
    assert!(!text(&out["citations"][0]["body"]).is_empty());
    let err = f.post(&path, &chair, ask("긴급 조치 범위밖"), 422).await;
    assert_eq!(err["error"]["code"], "AI_NO_EVIDENCE");
    assert!(err.get("text").is_none());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn only_facilitator_can_draft_minutes_from_current_meeting_without_posting() -> Result {
    let mut f = Fixture::managed().await?;
    let mock = attach(&mut f);
    let (_, chair, vice) = enable(&f).await;
    let mut users = vec![chair, vice];
    for i in 2..7 {
        users.push(f.sign_in(i).await);
    }
    let room = f.room("전체 광장").await?;
    let chat = format!("rooms/{room}/messages");
    f.post(&chat, &users[0], json!({"body":"회의 밖"}), 200)
        .await;
    let invite = (0..7).map(|n| f.user(n)).collect::<Vec<_>>();
    let m = f
        .post(
            &format!("rooms/{room}/meetings"),
            &users[0],
            json!({"title":"행사 준비","agenda":["장소 선정"],"invited":invite}),
            200,
        )
        .await;
    let id = text(&m["id"]);
    let url = format!("meetings/{id}");
    for user in &users {
        f.post(&format!("{url}/join"), user, json!({"consent":true}), 200)
            .await;
    }
    f.post(
        &format!("{url}/start"),
        &users[0],
        json!({"revision":1}),
        200,
    )
    .await;
    let path = f.collection(&format!("rooms/{room}/ai/minutes"));
    let query = |revision| json!({"meeting_id":id,"revision":revision,"provider":"openai"});
    f.post(&path, &users[0], query(2), 409).await;
    let msg = f
        .post(&chat, &users[1], json!({"body":"정정 전"}), 200)
        .await;
    f.change("PATCH",&format!("messages/{}",text(&msg["id"])),&users[1],
        json!({"version":1,"body":"2027-03-02까지 제가 운동장 예약하겠습니다. 연락처 010-1234-5678"}),"correct",200).await;
    f.post(&format!("{url}/votes"),&users[0],json!({"revision":2,"secret":true,"title":"운동장 사용","options":["찬성","반대"],"deadline":now()+3600,"excluded":[]}),200).await;
    let state = f.get(&users[0], &url, 200).await;
    let vote = format!("votes/{}", text(&state["meeting"]["polls"][0]["id"]));
    for user in &users {
        f.post(&format!("{vote}/ballots"), user, json!({"choice":0}), 200)
            .await;
    }
    f.post(&format!("{vote}/close"), &users[0], json!({}), 200)
        .await;
    f.post(&format!("{url}/end"), &users[0], json!({"revision":2}), 200)
        .await;
    f.post(&path, &users[1], query(3), 403).await;
    f.post(&path, &users[0], query(2), 409).await;
    let other = f.room("기획부").await?;
    f.post(
        &f.collection(&format!("rooms/{other}/ai/minutes")),
        &users[0],
        query(3),
        404,
    )
    .await;
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    let result = f.post(&path, &users[0], query(3), 200).await;
    assert_eq!(result["tasks"][0]["owner"], f.user(1));
    assert_eq!(result["tasks"][0]["due"], "2027-03-02");
    let state = f.get(&users[0], &url, 200).await;
    assert_eq!(state["meeting"]["phase"], "draft");
    assert_eq!(state["meeting"]["revision"], 3);
    assert!(state["meeting"]["minutes"].is_null());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    f.finish().await
}

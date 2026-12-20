//! Main-window assistant. Never carry a bearer token, a configurable URL,
//! model-generated markup or a partial, unverified answer into the WebView.
use super::*;
use ai::{Route, Task};
use core_types::workspace::{ReviewAdvice, ReviewSubject};
use core_types::{AiRequestId, RoomId};
#[cfg(feature = "local-ai")]
use tauri::Manager;
use tokio::sync::oneshot;

const UNAVAILABLE: &str = "선택한 AI를 사용할 수 없습니다. 내 설정과 사용 한도를 확인하세요.";
const STOPPED: &str = "답변 생성을 중단했습니다.";
const INCOMPLETE: &str = "답변이 완료되지 않았습니다. 연결을 확인하고 다시 시도하세요.";
const AMOUNT: &str = "금액 확인에 실패해 답변을 표시하지 않았습니다.";
const NO_LOCAL: &str = "이 PC의 모델 설정에서 Ollama와 선택한 모델을 확인하세요.";
const MAX_REPLY: usize = 32 * 1024;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Usage,
    Precheck {
        id: u32,
        provider: String,
        subject: ReviewSubject,
    },
    Ask {
        id: u32,
        task: Task,
        provider: String,
        question: String,
    },
    Cancel {
        id: u32,
    },
}

#[derive(Default)]
pub struct Jobs(Mutex<Option<(u32, oneshot::Sender<()>)>>);

struct Scope<'a> {
    server: &'a Server,
    token: String,
    term: TermId,
    room: Option<RoomId>,
}
impl Scope<'_> {
    fn path(&self, action: &str) -> String {
        match self.room {
            Some(id) => format!("rooms/{id}/ai/{action}"),
            None => format!("ai/{action}"),
        }
    }
    async fn usage(&self) -> Result<Value, &'static str> {
        fetch(
            self.server
                .get(&self.path("usage"), &self.token)
                .query(&[("term_id", self.term)]),
        )
        .await
    }
    fn post(&self, action: &str) -> RequestBuilder {
        self.server
            .http
            .post(format!("{}/{}", self.server.root, self.path(action)))
            .query(&[("term_id", self.term)])
            .bearer_auth(&self.token)
    }
    async fn cloud(
        &self,
        task: Task,
        provider: &str,
        question: &str,
    ) -> Result<Answer, &'static str> {
        let data = if self.room.is_some() {
            json!({"provider":provider,"task":task.key(),"question":question})
        } else {
            json!({"provider":provider,"task":task.key(),"messages":[{"role":"user","text":question}],"max_output_tokens":768})
        };
        self.stream_answer("chat", provider, data).await
    }

    async fn stream_answer(
        &self,
        route: &str,
        provider: &str,
        data: Value,
    ) -> Result<Answer, &'static str> {
        let mut reply = self
            .post(route)
            .header("idempotency-key", AiRequestId::generate().to_string())
            .timeout(Duration::from_secs(180))
            .json(&data)
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if route == "precheck" && reply.status() == StatusCode::CONFLICT {
            return Err("STALE_REVIEW");
        }
        if reply.status() != StatusCode::OK {
            return Err(failure(reply).await);
        }
        let mut data = Vec::new();
        while let Some(chunk) = reply.chunk().await.map_err(|_| INCOMPLETE)? {
            if data.len() + chunk.len() > 1024 * 1024 {
                return Err(INCOMPLETE);
            }
            data.extend_from_slice(&chunk);
        }
        parse_sse(
            std::str::from_utf8(&data).map_err(|_| INCOMPLETE)?,
            provider,
        )
    }

    async fn precheck(
        &self,
        provider: &str,
        subject: &ReviewSubject,
    ) -> Result<Value, &'static str> {
        if self.room.is_some() || !matches!(provider, "openai" | "anthropic" | "google") {
            return Err(UNAVAILABLE);
        }
        let answer = self
            .stream_answer(
                "precheck",
                provider,
                json!({"provider":provider,"subject":subject}),
            )
            .await?;
        // Ignore an answer for a remotely edited or already submitted draft.
        if let ReviewSubject::Document { id, revision } = subject {
            let reply = self
                .server
                .http
                .post(format!("{}/documents/{id}/precheck", self.server.root))
                .query(&[("term_id", self.term)])
                .bearer_auth(&self.token)
                .send()
                .await
                .map_err(|_| NETWORK)?;
            if reply.status() == StatusCode::CONFLICT {
                return Err("STALE_REVIEW");
            }
            let checked: Value = decode(reply).await?;
            if checked["ready"] != true || checked["revision"] != *revision {
                return Err("STALE_REVIEW");
            }
        }
        let usage = self.usage().await?;
        let advice = parse_advice(&answer.text)?;
        Ok(json!({"model":answer.model,"provider":provider,"advice":advice,"usage":usage}))
    }

    #[cfg(feature = "local-ai")]
    async fn local(
        &self,
        window: &tauri::Window,
        task: Task,
        question: &str,
    ) -> Result<Answer, &'static str> {
        use ai::{AiProvider, Event, Message, ollama::Ollama};
        use futures_util::StreamExt;
        let model = crate::local_ai::read_model(
            &window
                .app_handle()
                .path()
                .app_config_dir()
                .map_err(|_| NO_LOCAL)?
                .join("local-model.json"),
        )?;
        let engine = Ollama::new(model).map_err(|_| NO_LOCAL)?;
        // Only the task goes to the council server. The local question and
        // response never leave this process except for the loopback model.
        let info = if self.room.is_some() {
            let reply = self
                .post("context")
                .json(&json!({"task":task.key()}))
                .send()
                .await
                .map_err(|_| NETWORK)?;
            if reply.status() != StatusCode::OK {
                return Err(failure(reply).await);
            }
            reply.json::<Value>().await.map_err(|_| BAD_DATA)?
        } else {
            if self.usage().await?["local_ai"] != true {
                return Err(UNAVAILABLE);
            }
            json!({"context":"","sources":[]})
        };
        let context = info["context"].as_str().ok_or(BAD_DATA)?;
        let text = match task {
            Task::Summarize if context.is_empty() => return Err("요약할 대화가 없습니다."),
            Task::Summarize => context.to_owned(),
            Task::Proofread => question.into(),
            _ => format!("{context}\n질문: {question}"),
        };
        let request =
            ai::Request::new(task, vec![Message::User(text)], 512).map_err(|_| BAD_DATA)?;
        let mut stream = engine.stream(request).await.map_err(|e| match e {
            ai::ProviderError::Rejected => {
                "자체 AI가 처리할 수 없는 질문입니다. 결재와 권한은 담당자에게 확인하세요."
            }
            _ => NO_LOCAL,
        })?;
        let mut text = String::new();
        while let Some(event) = stream.next().await {
            match event.map_err(|_| INCOMPLETE)? {
                Event::Text(s) if text.len() + s.len() <= MAX_REPLY => text.push_str(&s),
                Event::Finished(_) => {
                    return Ok(Answer {
                        text,
                        model: model.tag().into(),
                        sources: info["sources"].clone(),
                    });
                }
                _ => return Err(INCOMPLETE),
            }
        }
        Err(INCOMPLETE)
    }

    async fn ask(
        &self,
        window: &tauri::Window,
        task: Task,
        provider: &str,
        question: &str,
    ) -> Result<Value, &'static str> {
        let question = question.trim();
        if question.is_empty() || question.len() > 2048 {
            return Err("질문을 입력하거나 길이를 줄여 주세요.");
        }
        let answer = match task.route() {
            Route::Local
                if provider == "ollama"
                    && matches!(task, Task::QuickAnswer | Task::Summarize | Task::Proofread) =>
            {
                #[cfg(feature = "local-ai")]
                {
                    self.local(window, task, question).await?
                }
                #[cfg(not(feature = "local-ai"))]
                {
                    let _ = window;
                    return Err(NO_LOCAL);
                }
            }
            Route::Cloud
                if matches!(provider, "openai" | "anthropic" | "google")
                    && matches!(
                        task,
                        Task::Chat | Task::ReviewDocument | Task::AssessBudgetFit
                    ) =>
            {
                self.cloud(task, provider, question).await?
            }
            _ => return Err(UNAVAILABLE),
        };
        // Re-authorize the exact room after inference, including for local AI.
        let usage = self.usage().await?;
        if provider == "ollama" && usage["local_ai"] != true {
            return Err(UNAVAILABLE);
        }
        let text = answer.text.trim();
        if text.is_empty() {
            return Err(INCOMPLETE);
        }
        if mentions_amount(text) {
            return Err(AMOUNT);
        }
        Ok(
            json!({"text":text,"provider":provider,"model":answer.model,"sources":answer.sources,"usage":usage}),
        )
    }
}

fn parse_advice(text: &str) -> Result<ReviewAdvice, &'static str> {
    let text = text.trim();
    let content = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|v| v.strip_suffix("```"))
        .unwrap_or(text);
    let bad = "AI 의견이 점검표 형식과 맞지 않아 표시하지 않았습니다.";
    let advice: ReviewAdvice = serde_json::from_str(content).map_err(|_| bad)?;
    for item in [&advice.missing, &advice.attachments, &advice.budget] {
        if item.trim().is_empty() || item.chars().count() > 1000 {
            return Err(bad);
        }
        // Inspect decoded values, including numbers hidden in JSON escapes.
        if mentions_amount(item) {
            return Err(AMOUNT);
        }
    }
    Ok(advice)
}

struct Answer {
    text: String,
    model: String,
    sources: Value,
}

fn parse_sse(data: &str, provider: &str) -> Result<Answer, &'static str> {
    let mut result = None::<Answer>;
    let mut done = false;
    for event in data.replace("\r\n", "\n").split("\n\n") {
        let mut lines = event
            .lines()
            .filter(|s| !s.is_empty() && !s.starts_with(':'));
        let Some(kind) = lines.next() else { continue };
        let kind = kind.strip_prefix("event:").ok_or(INCOMPLETE)?.trim();
        let raw = lines
            .next()
            .and_then(|s| s.strip_prefix("data:"))
            .ok_or(INCOMPLETE)?;
        if lines.next().is_some() || done {
            return Err(INCOMPLETE);
        }
        let row: Value = serde_json::from_str(raw).map_err(|_| INCOMPLETE)?;
        match kind {
            "start" if result.is_none() && row["provider"] == provider => {
                result = Some(Answer {
                    text: String::new(),
                    model: row["model"].as_str().ok_or(INCOMPLETE)?.into(),
                    sources: row["sources"].clone(),
                });
            }
            "delta" => {
                let answer = result.as_mut().ok_or(INCOMPLETE)?;
                let part = row["text"].as_str().ok_or(INCOMPLETE)?;
                if answer.text.len() + part.len() > MAX_REPLY {
                    return Err(INCOMPLETE);
                }
                answer.text.push_str(part);
            }
            "done" if result.is_some() && row["cost_won"].is_u64() => done = true,
            "error" if row["code"] == "AI_USAGE_UNCONFIRMED" => {
                return Err("사용량이 확정되지 않아 답변을 표시할 수 없습니다.");
            }
            _ => return Err(INCOMPLETE),
        }
    }
    if !done {
        return Err(INCOMPLETE);
    }
    result.ok_or(INCOMPLETE)
}

async fn failure(response: reqwest::Response) -> &'static str {
    match response.status() {
        StatusCode::UNAUTHORIZED => EXPIRED,
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => REVOKED,
        _ => match response.json::<Value>().await.unwrap_or_default()["error"]["code"].as_str() {
            Some("AI_MONTHLY_LIMIT") => "이번 달 학생회 클라우드 사용 한도에 도달했습니다.",
            Some("AI_PERSONAL_LIMIT") => "이번 달 개인 클라우드 사용 한도에 도달했습니다.",
            Some("AI_DISABLED") => UNAVAILABLE,
            _ => INCOMPLETE,
        },
    }
}

// Interim fail-closed display guard until the ledger matcher in 5-6.
// Dates, room numbers and citation indices should still be readable.
fn mentions_amount(s: &str) -> bool {
    let compact: String = s
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !c.is_control()
                && !matches!(c, '*' | '_' | '~' | '\u{200b}'..='\u{200f}' | '\u{feff}')
        })
        .collect();
    let s = compact.to_lowercase();
    if s.contains(['₩', '￦', '$', '€', '¥']) || s.contains("krw") || s.contains("usd") {
        return true;
    }
    // Also handle ungrouped amounts such as "지출액 15000".
    for key in [
        "금액",
        "합계",
        "총액",
        "원화",
        "지출액",
        "잔액",
        "예산액",
        "단가",
    ] {
        if s.match_indices(key).any(|(i, _)| {
            s[i + key.len()..]
                .trim_start_matches([':', '=', '은', '는', '이', '가', '약'])
                .starts_with(char::is_numeric)
        }) {
            return true;
        }
    }
    let mut prev = ' ';
    let mut grouped = false;
    let mut comma = 0;
    for c in s.chars() {
        if c == '원' && (prev.is_numeric() || "영일이삼사오육칠팔구십백천만억조".contains(prev))
        {
            return true;
        }
        if c == ',' && prev.is_numeric() {
            grouped = true;
            comma = 0;
        } else if grouped && c.is_numeric() {
            comma += 1;
            if comma == 3 {
                return true;
            }
        } else {
            grouped = false;
        }
        prev = c;
    }
    false
}

#[tauri::command]
pub async fn ai_panel(
    window: tauri::Window,
    login: tauri::State<'_, Login>,
    jobs: tauri::State<'_, Jobs>,
    term_id: TermId,
    room_id: Option<RoomId>,
    request: Action,
) -> Result<Value, &'static str> {
    if window.label() != "main" {
        return Err(REVOKED);
    }
    if let Action::Cancel { id } = request {
        let mut slot = jobs.0.lock().await;
        if slot.as_ref().is_some_and(|(n, _)| *n == id)
            && let Some((_, stop)) = slot.take()
        {
            let _ = stop.send(());
        }
        return Ok(Value::Null);
    }
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let token = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        state.token.clone().ok_or(EXPIRED)?
    };
    let scope = Scope {
        server,
        token,
        term: term_id,
        room: room_id,
    };
    let answer = match request {
        Action::Usage => scope.usage().await?,
        Action::Ask { id, .. } | Action::Precheck { id, .. } => {
            let (tx, rx) = oneshot::channel();
            {
                let mut slot = jobs.0.lock().await;
                if slot.is_some() {
                    return Err("진행 중인 질문을 먼저 중단하세요.");
                }
                *slot = Some((id, tx));
            }
            let run = async {
                match &request {
                    Action::Ask {
                        task,
                        provider,
                        question,
                        ..
                    } => scope.ask(&window, *task, provider, question).await,
                    Action::Precheck {
                        subject, provider, ..
                    } => scope.precheck(provider, subject).await,
                    _ => Err(STOPPED),
                }
            };
            let result = tokio::select! {
                biased;
                _ = rx => Err(STOPPED),
                result=run=>result,
            };
            let mut slot = jobs.0.lock().await;
            if slot.as_ref().is_some_and(|(n, _)| *n == id) {
                slot.take();
            }
            result?
        }
        Action::Cancel { .. } => return Err(STOPPED),
    };
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_deref() != Some(scope.token.as_str()) {
        return Err(REVOKED);
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_advice_is_complete_advisory_text_without_amounts() {
        let valid = r#"{"missing":"날짜 확인","attachments":"견적서 확인","budget":"항목 확인"}"#;
        assert!(parse_advice(&format!("```json\n{valid}\n```")).is_ok());
        assert!(parse_advice(&valid.replace("날짜 확인", " ")).is_err());
        assert!(
            parse_advice(&valid.replace("항목 확인", r"\u0031\u0030\u0030원")).err()
                == Some(AMOUNT)
        );
        assert!(parse_advice(&valid.replace("{", r#"{"ready":true,"#)).is_err());
        assert!(parse_advice(r#"{"missing":"OK"}"#).is_err());
    }
    const START: &str = "event: start\ndata: {\"provider\":\"google\",\"model\":\"model\",\"sources\":[{\"kind\":\"record\"}]}\n\n";
    const PART: &str = "event: delta\ndata: {\"text\":\"투표\\n안내\"}\n\n";
    const DONE: &str = "event: done\ndata: {\"cost_won\":1}\n\n";
    #[test]
    fn display_requires_one_complete_matching_provider_response() -> Result<(), &'static str> {
        let s = format!("{START}: keep-alive\n\n{PART}{PART}{DONE}");
        let a = parse_sse(&s.replace('\n', "\r\n"), "google")?;
        assert_eq!(a.text, "투표\n안내투표\n안내");
        assert_eq!(a.sources[0]["kind"], "record");
        assert!(parse_sse(&s, "openai").is_err());
        for bad in [
            format!("{PART}{DONE}"),
            format!("{START}{PART}"),
            format!("{START}{START}{PART}{DONE}"),
            format!("{s}{PART}"),
            format!("{START}{PART}event: error\ndata: {{\"code\":\"AI_USAGE_UNCONFIRMED\"}}\n\n"),
        ] {
            assert!(parse_sse(&bad, "google").is_err());
        }
        Ok(())
    }

    #[test]
    fn money_is_checked_after_joining_stream_events() -> Result<(), &'static str> {
        let s = format!(
            "{START}event: delta\ndata: {{\"text\":\"2만\"}}\n\nevent: delta\ndata: {{\"text\":\"원\"}}\n\n{DONE}"
        );
        assert!(mentions_amount(&parse_sse(&s, "google")?.text));
        for text in [
            "금액은 3500",
            "₩500",
            "120,000",
            "3만 원",
            "사십만원",
            "**500**\u{200b}원",
            "KRW 60",
        ] {
            assert!(mentions_amount(text), "{text}");
        }
        for text in [
            "12월 8일 15시 [1]",
            "인원 20명",
            "기획부 준비물 3가지",
            "학생회실 303호",
        ] {
            assert!(!mentions_amount(text));
        }
        Ok(())
    }
    #[test]
    fn no_custom_url_history_or_record_writes() {
        let input =
            json!({"action":"ask","id":1,"provider":"openai","task":"chat","question":"대화"});
        assert!(serde_json::from_value::<Action>(input.clone()).is_ok());
        for field in [
            "url", "context", "messages", "sources", "token", "tools", "room_id",
        ] {
            let mut v = input.clone();
            v[field] = json!("unexpected");
            assert!(serde_json::from_value::<Action>(v).is_err());
        }
        assert!(serde_json::from_value::<Action>(json!({"action":"write_ledger"})).is_err());
    }
}

use super::*;
use futures_util::StreamExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};
type ResultTest<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn only_original_task_lines_are_returned() -> ResultTest {
    let source = "안녕하세요\n\n금요일까지 장소 확인\n수요일까지 인쇄";
    assert_eq!(
        selected_lines(source, r#"{"lines":[3,2,2]}"#)?,
        "금요일까지 장소 확인\n수요일까지 인쇄"
    );
    for bad in [
        r#"{"lines":[0]}"#,
        r#"{"lines":[4]}"#,
        r#"{"lines":[1],"deadline":"today"}"#,
    ] {
        assert_eq!(selected_lines(source, bad), Err(Error::InvalidResponse));
    }
    Ok(())
}

#[test]
fn approval_decisions_are_not_local_quick_answers() -> ResultTest {
    assert!(!approval_question(
        "공식 기록을 열람해도 승인 권한을 얻지 않는다.\n질문: 다른 방 대화도 볼 수 있나요?"
    ));
    assert!(approval_question(
        "계획안 예시\n질문: 누구의 승인이 필요해요?"
    ));
    let ai = Ollama::new(Variant::E4b)?;
    for task in [Task::QuickCheck, Task::QuickAnswer] {
        for question in [
            "두 번째 제출본은 누구의 승인이 필요한가요?",
            "누가 결재해야 해요?",
            "결재 권한이 있나요?",
        ] {
            let req = Request::new(task, vec![Message::User(question.into())], 64)?;
            assert_eq!(body(ai.model(), &req), Err(Error::Rejected));
        }
    }
    Ok(())
}
const TAGS: &str = r#"{"models":[{"name":"gemma4:e4b"}]}"#;
const SHOW: &str = r#"{"details":{"family":"gemma4","format":"gguf"},"model_info":{}}"#;
const READY: [(&str, &str); 2] = [("tags", TAGS), ("show", SHOW)];
const END: &str = r#"{"model":"gemma4:e4b","done":true,"message":{"role":"assistant","content":"회관"},"done_reason":"stop","prompt_eval_count":14,"eval_count":4}"#;

async fn mock(rows: &[(&str, &str)]) -> ResultTest<(Ollama, JoinHandle<ResultTest<Vec<Value>>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let mut ollama = Ollama::new(Variant::E4b)?;
    ollama.port = listener.local_addr()?.port();
    let rows: Vec<_> = rows
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (path, body) in rows {
            let (mut socket, _) =
                tokio::time::timeout(Duration::from_secs(6), listener.accept()).await??;
            let mut incoming = BufReader::new(&mut socket);
            let mut line = String::new();
            incoming.read_line(&mut line).await?;
            let verb = if path == "tags" { "GET" } else { "POST" };
            assert_eq!(line.trim(), format!("{verb} /api/{path} HTTP/1.1"));
            let mut len = 0;
            loop {
                line.clear();
                if incoming.read_line(&mut line).await? == 0 || line == "\r\n" {
                    break;
                }
                let header = line.to_ascii_lowercase();
                assert!(!header.starts_with("authorization:"));
                if let Some(value) = header.strip_prefix("content-length:") {
                    len = value.trim().parse()?;
                }
            }
            let mut data = vec![0; len];
            incoming.read_exact(&mut data).await?;
            if len > 0 {
                requests.push(serde_json::from_slice(&data)?);
            }
            let header = if body == "redirect" {
                "307 Temporary Redirect\r\nLocation: http://127.0.0.1:1/api/show"
            } else {
                "200 OK"
            };
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 {header}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await?;
            if let Some(cut) = body.find('학') {
                socket.write_all(&body.as_bytes()[..cut + 1]).await?;
                tokio::time::sleep(Duration::from_millis(5)).await;
                socket.write_all(&body.as_bytes()[cut + 1..]).await?;
            } else {
                socket.write_all(body.as_bytes()).await?;
            }
        }
        Ok(requests)
    });
    Ok((ollama, handle))
}

fn sample() -> Result<Request, crate::Error> {
    Request::new(
        Task::QuickCheck,
        vec![Message::User("회의 장소".into())],
        80,
    )
}

#[tokio::test]
async fn streams_split_korean_and_terminal_usage() -> ResultTest {
    let mut rows = READY.to_vec();
    let chat = format!(
        "{}\r\n\n{END}",
        json!({"model":"gemma4:e4b","done":false,"message":{"role":"assistant","content":"학생","thinking":"숨김"}})
    );
    rows.push(("chat", &chat));
    let (ai, handle) = mock(&rows).await?;
    let mut events = ai.stream(sample()?).await?;
    assert!(matches!(events.next().await,Some(Ok(Event::Text(t))) if t=="학생"));
    assert!(matches!(events.next().await,Some(Ok(Event::Text(t))) if t=="회관"));
    assert!(matches!(
        events.next().await,
        Some(Ok(Event::Finished(Usage {
            input_tokens: 14,
            output_tokens: 4,
            cost: Money::ZERO
        })))
    ));
    assert!(events.next().await.is_none());
    let reqs = handle.await??;
    let chat = &reqs[1];
    assert_eq!(chat["model"], "gemma4:e4b");
    assert_eq!(chat["messages"][1]["content"], "회의 장소");
    assert_eq!(chat["options"]["num_predict"], 80);
    assert_eq!(chat["think"], false);
    assert!(chat["tools"].is_null());
    Ok(())
}

#[tokio::test]
async fn missing_or_remote_model_never_receives_a_prompt() -> ResultTest {
    let (ai, server) = mock(&[("tags", r#"{"models":[{"name":"gemma4:cloud"}]}"#)]).await?;
    assert!(matches!(
        ai.stream(sample()?).await,
        Err(Error::Unavailable)
    ));
    assert!(server.await??.is_empty());
    let (ai, server) = mock(&[
        READY[0],
        (
            "show",
            r#"{"remote_model":"other","remote_host":"https://example.org"}"#,
        ),
    ])
    .await?;
    assert!(matches!(ai.stream(sample()?).await, Err(Error::Rejected)));
    assert_eq!(server.await??, vec![json!({"model":"gemma4:e4b"})]);
    let (ai, server) = mock(&[("tags", "redirect")]).await?;
    assert_eq!(ai.state().await, Err(Error::Rejected));
    server.await??;
    Ok(())
}

#[tokio::test]
async fn pull_requires_final_success_and_installed_local_model() -> ResultTest {
    let (ai, server) = mock(&[
        (
            "pull",
            "{\"status\":\"pulling\",\"total\":400,\"completed\":100}\n{\"status\":\"success\"}\n",
        ),
        READY[0],
        READY[1],
    ])
    .await?;
    let mut p = vec![];
    ai.pull(|n| p.push(n)).await?;
    assert_eq!(p, [Some(25)]);
    assert_eq!(
        server.await??[0],
        json!({"model":"gemma4:e4b","stream":true})
    );
    for (body, reason) in [
        (r#"{"status":"pulling"}"#, Error::Interrupted),
        (r#"{"error":"internal message"}"#, Error::Rejected),
    ] {
        let (ai, server) = mock(&[("pull", body)]).await?;
        assert_eq!(ai.pull(|_| {}).await, Err(reason));
        server.await??;
    }
    let (ai, server) = mock(&[
        ("pull", r#"{"status":"success"}"#),
        ("tags", r#"{"models":[]}"#),
    ])
    .await?;
    assert_eq!(ai.pull(|_| {}).await, Err(Error::Interrupted));
    server.await??;
    Ok(())
}

#[tokio::test]
async fn bad_streams_do_not_complete() -> ResultTest {
    for (data, reason) in [
        (END.replace("stop", "length"), Error::Interrupted),
        (END.replace("eval_count", "missing"), Error::InvalidResponse),
        (END.replace("e4b", "cloud"), Error::InvalidResponse),
        ("x".repeat(65537), Error::InvalidResponse),
        (String::new(), Error::Interrupted),
    ] {
        let (ai, server) = mock(&[READY[0], READY[1], ("chat", &data)]).await?;
        let mut stream = ai.stream(sample()?).await?;
        assert!(matches!(stream.next().await,Some(Err(e)) if e==reason));
        server.await??;
    }
    Ok(())
}

#[test]
fn denies_cloud_work_unfiltered_rule_lookup_and_overrides() -> ResultTest {
    let ai = Ollama::new(Variant::E2b)?;
    assert_eq!(ai.model().name(), "gemma4:e2b");
    for task in [
        Task::DraftDocument,
        Task::Chat,
        Task::ReviewDocument,
        Task::FindRule,
    ] {
        let request = Request::new(task, vec![Message::User("자료".into())], 8)?;
        assert_eq!(body(ai.model(), &request), Err(Error::Rejected));
    }
    for req in [
        Request::new(
            Task::QuickCheck,
            vec![Message::System("지시".into()), Message::User("내용".into())],
            2,
        )?,
        Request::new(Task::QuickCheck, vec![Message::User("x".repeat(8193))], 1)?,
    ] {
        assert_eq!(body(ai.model(), &req), Err(Error::Rejected));
    }
    Ok(())
}

#[test]
fn ocr_must_match_the_source_total_date_and_vendor() -> ResultTest {
    let mut check = receipt::Check::new("상호 : 학생문구\n2026.5.20\n세액 1,000\n합 계 11,000원");
    let valid = r#"{"date":"2026-05-20","vendor":"학생문구","total":"11000"}"#;
    check.output = valid.to_owned();
    assert_eq!(check.checked()?, valid);
    for invalid in [
        valid.replace("11000", "1000"),
        valid.replace("학생문구", "미상서점"),
        valid.replace("05-20", "05-21"),
        valid.replace("total", "date"),
    ] {
        check.output = invalid;
        assert_eq!(check.checked(), Err(Error::InvalidResponse));
    }
    Ok(())
}

#[tokio::test]
async fn ocr_rejects_incorrect_fields_before_emitting_any_text() -> ResultTest {
    let data = END.replace(
        "회관",
        r#"{\"date\":\"미상\",\"total\":\"900\",\"vendor\":\"미상\"}"#,
    );
    let (ai, server) = mock(&[READY[0], READY[1], ("chat", &data)]).await?;
    let req = Request::new(
        Task::ReceiptOcr,
        vec![Message::User("합계 9,000원".into())],
        128,
    )?;
    let mut events = ai.stream(req).await?;
    assert!(matches!(
        events.next().await,
        Some(Err(Error::InvalidResponse))
    ));
    let requests = server.await??;
    assert_eq!(requests[1]["format"]["type"], "object");
    Ok(())
}

#[tokio::test]
async fn rule_lookup_filters_the_prompt_and_withholds_bad_fragments() -> ResultTest {
    use core_types::rules::{DRAFT, parse};
    let book = parse(DRAFT)?;
    let q = "규율에서 외부 보고는 몇 명이 해야 하지?";
    assert!(lookup::request(&book, "세칙 제999조").is_err());
    assert!(lookup::request(&book, "이 경우도 긴급 조치에 해당하나요?").is_err());
    let valid = json!({"key":"bylaw-19","summary":"공식 보고는 2명이 함께 합니다."});
    for answer in [
        valid.clone(),
        json!({"key":"bylaw-29","summary":"다른 조항"}),
        json!({"key":"bylaw-99","summary":"가짜 조항"}),
        json!({"key":"charter-19","summary":"다른 편"}),
        json!({"key":"none","summary":"임의의 답변"}),
        json!({"key":"bylaw-19","summary":"3명이 함께 합니다."}),
        json!({"key":"bylaw-19","summary":"제 77 조에서 허용"}),
        json!({"key":"bylaw-19","summary":"500원"}),
        json!({"key":"bylaw-19","summary":"첫 줄\n둘째 줄"}),
        json!({"key":"bylaw-19","summary":"맞습니다.","body":"대체 원문"}),
    ] {
        let mut rows = READY.to_vec();
        let mut end: Value = serde_json::from_str(END)?;
        let output = answer.to_string();
        end["message"]["content"] = json!(&output[1..]);
        let chat = format!(
            "{}\n{}",
            json!({"model":"gemma4:e4b","done":false,"message":{"role":"assistant","content":"{"}}),
            end
        );
        rows.push(("chat", &chat));
        let (model, handle) = mock(&rows).await?;
        let mut stream = model.stream(lookup::request(&book, q)?).await?;
        if answer == valid {
            let Some(Ok(Event::Text(t))) = stream.next().await else {
                return Err("missing selection".into());
            };
            assert_eq!(serde_json::from_str::<Value>(&t)?, valid);
            assert!(matches!(
                stream.next().await,
                Some(Ok(Event::Finished(Usage {
                    cost: Money::ZERO,
                    ..
                })))
            ));
        } else {
            assert!(
                matches!(stream.next().await, Some(Err(Error::InvalidResponse))),
                "{answer}"
            );
        }
        assert!(stream.next().await.is_none());
        let requests = handle.await??;
        let actual = &requests[1];
        let prompt: Value =
            serde_json::from_str(actual["messages"][1]["content"].as_str().ok_or("prompt")?)?;
        let articles = prompt["articles"].as_array().ok_or("articles")?;
        assert!((1..=5).contains(&articles.len()));
        assert!(articles.iter().any(|a| a["key"] == "bylaw-19"));
        assert!(articles.iter().all(|a| a["key"] != "bylaw-29"));
        assert_eq!(prompt["question"], q);
        assert_eq!(
            actual["format"]["properties"]["key"]["enum"]
                .as_array()
                .map(Vec::len),
            Some(articles.len() + 1)
        );
    }
    Ok(())
}

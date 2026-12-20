#![allow(clippy::unwrap_used)]
use super::*;
use ai::{Event, ProviderError, Usage};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use futures_util::StreamExt;
use serde_json::Value;
use tokio::net::TcpListener;

fn rates() -> Rates {
    Rates::new(Money::new(100_000).unwrap(), Money::new(200_000).unwrap()).unwrap()
}
fn turn(role: &str, text: &str) -> Turn {
    Turn {
        role: role.to_owned(),
        text: text.to_owned(),
    }
}

#[test]
fn mask_normalizes_digits_and_preserves_surrounding_korean_text() {
    for (v, expected) in [
        ("학번 202601234입니다", "학번 [개인정보]입니다"),
        ("학번: 123456", "학번: [개인정보]"),
        ("연락처 ٠١٠-١٢٣٤-٥٦٧٨", "연락처 [개인정보]"),
        (
            "연락 ０１０－１２３４－５６７８ 부탁",
            "연락 [개인정보] 부탁",
        ),
        ("계좌 123 4567 89-00.", "계좌 [개인정보]."),
        (
            "010\u{200b}0000\u{2060}1234, 02.123.4567",
            "[개인정보], [개인정보]",
        ),
        ("+82 (10) 1234-5678", "+[개인정보]"),
        ("안건 2개, 제19조, 5만 원", "안건 2개, 제19조, 5만 원"),
        ("2026-12-01 / 12345678", "[개인정보]"),
    ] {
        assert_eq!(mask::redact(v), expected);
    }
}

#[test]
fn only_configured_cloud_adapters_can_be_selected() {
    let cloud = Cloud::configured(|k| match k {
        "OPENAI_API_KEY" | "GOOGLE_API_KEY" => Some("fixture".into()),
        "COUNCIL_OPENAI_MODEL" => Some("model-1".into()),
        "COUNCIL_GOOGLE_MODEL" => Some("not/a/path".into()),
        "COUNCIL_OPENAI_INPUT_WON_PER_MILLION"
        | "COUNCIL_OPENAI_OUTPUT_WON_PER_MILLION"
        | "COUNCIL_GOOGLE_INPUT_WON_PER_MILLION"
        | "COUNCIL_GOOGLE_OUTPUT_WON_PER_MILLION" => Some("120".into()),
        _ => None,
    });
    assert_eq!(cloud.models().count(), 1);
    assert!(cloud.get("openai").is_some());
    assert!(cloud.get("google").is_none());
    assert!(Cloud::configured(|_| None).models().next().is_none());
    assert!(
        Cloud::configured(|_| Some("x".to_owned()))
            .models()
            .next()
            .is_none()
    );
}

#[test]
fn cost_rounds_once_per_request_and_overflow_is_not_free() {
    assert_eq!(rates().cost(2, 1).unwrap().won(), 1);
    assert_eq!(rates().cost(10, 5).unwrap().won(), 2);
    let too_much = Money::new(i64::MAX).unwrap();
    assert!(Rates::new(too_much, too_much).unwrap().cost(2, 1).is_none());
    assert!(Rates::new(Money::ZERO, too_much).is_none());
}

#[test]
fn local_tasks_and_client_system_or_tool_prompts_are_never_dispatched() {
    for task in [Task::QuickAnswer, Task::FindRule, Task::ReceiptOcr] {
        assert!(prepare(task, vec![turn("user", "정리")], 128).is_none());
    }
    for role in ["developer", "system", "assistant", "tool"] {
        assert!(prepare(Task::Chat, vec![turn(role, "글")], 64).is_none());
    }
    assert!(prepare(Task::Chat, vec![turn("user", "글")], 4097).is_none());
}

fn question() -> Request {
    prepare(
        Task::Chat,
        vec![
            turn("user", "학번 202699999"),
            turn("assistant", "010-0000-0000"),
            turn("user", "계좌 123456789012"),
        ],
        64,
    )
    .unwrap()
}

async fn upstream(p: Provider, body: &'static str, status: StatusCode) -> http::Adapter {
    // The URL override exists only in the test build. The client can't supply one.
    let mut adapter =
        http::Adapter::new(Model::new(p, "sample-v1").unwrap(), rates(), "fixture").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    adapter.use_test_server(addr);
    let route = Router::new().route(
        "/test",
        post(
            move |headers: HeaderMap, Json(value): Json<Value>| async move {
                let encoded = value.to_string();
                for private in ["202699999", "010-0000", "123456789012", "fixture"] {
                    assert!(!encoded.contains(private));
                }
                assert_eq!(encoded.matches("[개인정보]").count(), 3);
                match p {
                    Provider::OpenAi => {
                        assert_eq!(headers["authorization"], "Bearer fixture");
                        assert_eq!(value["store"], false);
                        assert_eq!(value["max_output_tokens"], 64);
                        assert_eq!(value["stream"], true);
                        assert_eq!(value["input"][1]["role"], "assistant");
                    }
                    Provider::Anthropic => {
                        assert_eq!(headers["x-api-key"], "fixture");
                        assert!(headers.contains_key("anthropic-version"));
                        assert_eq!(value["max_tokens"], 64);
                        assert_eq!(value["messages"][1]["role"], "assistant");
                        assert_eq!(value["stream"], true);
                    }
                    Provider::Google => {
                        assert_eq!(headers["x-goog-api-key"], "fixture");
                        assert_eq!(value["contents"][1]["role"], "model");
                        assert_eq!(value["generationConfig"]["maxOutputTokens"], 64);
                    }
                    _ => unreachable!(),
                }
                (
                    status,
                    [("content-type", "text/event-stream; charset=utf-8")],
                    body,
                )
            },
        ),
    );
    tokio::spawn(async move {
        axum::serve(listener, route).await.unwrap();
    });
    adapter
}

async fn verify(p: Provider, body: &'static str) {
    let provider = upstream(p, body, StatusCode::OK).await;
    let mut response = provider.stream(question()).await.unwrap();
    assert!(matches!(response.next().await,Some(Ok(Event::Text(v))) if v=="준비"));
    let Some(Ok(Event::Finished(usage))) = response.next().await else {
        panic!("missing usage")
    };
    assert_eq!(
        usage,
        Usage {
            input_tokens: 10,
            output_tokens: 5,
            cost: Money::new(2).unwrap()
        }
    );
    assert!(response.next().await.is_none());
}

#[tokio::test]
async fn openai_responses_wire_contract() {
    verify(Provider::OpenAi,r#"event: response.output_text.delta
data: {"type":"response.output_text.delta","delta":"준비"}

data: {"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":10,"output_tokens":5}}}

"#).await;
}

#[tokio::test]
async fn anthropic_cumulative_counts_and_only_text_deltas() {
    verify(Provider::Anthropic,r#"data: {"type":"message_start","message":{"usage":{"input_tokens":8,"cache_read_input_tokens":2,"output_tokens":1}}}

data: {"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"private"}}

data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"준비"}}

data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}

data: {"type":"message_stop"}

"#).await;
}

#[tokio::test]
async fn gemini_hidden_thoughts_count_but_are_not_emitted() {
    verify(Provider::Google,r#"data: {"candidates":[{"content":{"parts":[{"thought":true,"text":"private"},{"text":"준비"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":3,"thoughtsTokenCount":2,"totalTokenCount":15}}

"#).await;
}

#[tokio::test]
async fn external_errors_and_partial_usage_are_never_exposed_as_completion() {
    let rejected = upstream(Provider::Google, "provider body", StatusCode::UNAUTHORIZED).await;
    assert_eq!(
        rejected.stream(question()).await.err(),
        Some(ProviderError::Rejected)
    );
    let invalid = upstream(
        Provider::OpenAi,
        "data: {\"type\":\"error\",\"message\":\"private\"}\n\n",
        StatusCode::OK,
    )
    .await;
    assert!(matches!(
        invalid.stream(question()).await.unwrap().next().await,
        Some(Err(ProviderError::InvalidResponse))
    ));
    let truncated = upstream(
        Provider::Anthropic,
        "data: {\"type\":\"ping\"}\n\n",
        StatusCode::OK,
    )
    .await;
    assert!(matches!(
        truncated.stream(question()).await.unwrap().next().await,
        Some(Err(ProviderError::Interrupted))
    ));
}

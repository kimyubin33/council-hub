use super::{Rates, message, sse};
use ai::{AiProvider, Message, Model, Provider, ProviderError, Request, Response};
use async_trait::async_trait;
use reqwest::{Client, header::HeaderValue};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) struct Adapter {
    model: Model,
    rates: Rates,
    token: HeaderValue,
    url: String,
    client: Client,
}

impl Adapter {
    #[cfg(test)]
    pub(super) fn use_test_server(&mut self, addr: std::net::SocketAddr) {
        assert!(addr.ip().is_loopback());
        self.url = format!("http://{addr}/test");
        self.client = Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| unreachable!());
    }

    pub(super) fn new(model: Model, rates: Rates, key: &str) -> Option<Self> {
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return None;
        }
        let (url, mut token) = match model.provider() {
            Provider::OpenAi => (
                "https://api.openai.com/v1/responses".to_owned(),
                HeaderValue::from_str(&format!("Bearer {key}")).ok()?,
            ),
            Provider::Anthropic => (
                "https://api.anthropic.com/v1/messages".to_owned(),
                HeaderValue::from_str(key).ok()?,
            ),
            Provider::Google => {
                if !model
                    .name()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return None;
                }
                (
                    format!(
                        "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
                        model.name()
                    ),
                    HeaderValue::from_str(key).ok()?,
                )
            }
            Provider::Ollama => return None,
        };
        token.set_sensitive(true);
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(100))
            .build()
            .ok()?;
        Some(Self {
            model,
            rates,
            token,
            url,
            client,
        })
    }

    fn payload(&self, request: &Request) -> Value {
        let (system, turns) = match request.messages().split_first() {
            Some((Message::System(text), rest)) => (text.as_str(), rest),
            _ => ("", request.messages()),
        };
        let max = request.max_output_tokens();
        let model = self.model.name();
        let messages = || {
            turns
                .iter()
                .map(|m| {
                    let (text, role) = message(m);
                    json!({"role":role,"content":text})
                })
                .collect::<Vec<_>>()
        };
        match self.model.provider() {
            Provider::OpenAi => json!({"model":model,"stream":true,"store":false,
                "instructions":system,"input":messages(),"max_output_tokens":max}),
            Provider::Anthropic => json!({"model":model,"stream":true,"system":system,
                "messages":messages(),"max_tokens":max}),
            Provider::Google => {
                let contents = turns
                    .iter()
                    .map(|m| {
                        let (text, role) = message(m);
                        let role = if role == "assistant" { "model" } else { "user" };
                        json!({"role":role,"parts":[{"text":text}]})
                    })
                    .collect::<Vec<_>>();
                json!({"systemInstruction":{"parts":[{"text":system}]},"contents":contents,
                    "generationConfig":{"maxOutputTokens":max,"candidateCount":1}})
            }
            Provider::Ollama => Value::Null,
        }
    }
}

#[async_trait]
impl AiProvider for Adapter {
    fn model(&self) -> &Model {
        &self.model
    }

    async fn stream(&self, request: Request) -> Result<Response<'_>, ProviderError> {
        let builder = self
            .client
            .post(&self.url)
            .header("accept", "text/event-stream")
            .json(&self.payload(&request));
        let builder = match self.model.provider() {
            Provider::OpenAi => builder.header("authorization", self.token.clone()),
            Provider::Anthropic => builder
                .header("x-api-key", self.token.clone())
                .header("anthropic-version", "2026-10-21"),
            Provider::Google => builder.header("x-goog-api-key", self.token.clone()),
            Provider::Ollama => return Err(ProviderError::Rejected),
        };
        let response = builder
            .send()
            .await
            .map_err(|_| ProviderError::Unavailable)?;
        if !response.status().is_success() {
            return Err(if response.status().is_client_error() {
                ProviderError::Rejected
            } else {
                ProviderError::Unavailable
            });
        }
        if !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| {
                s.split(';')
                    .next()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/event-stream"))
            })
        {
            return Err(ProviderError::InvalidResponse);
        }
        Ok(sse::decode(response, self.model.provider(), self.rates))
    }
}

//! Provider-independent streaming. A provider receives only the prepared
//! request. Authentication, context selection, and any writes stay outside.
pub mod amounts;
#[cfg(feature = "ollama")]
pub mod ollama;
mod policy;
mod stream;

use async_trait::async_trait;
use core_types::{AiRequestId, Money, OrgId, TermId, UserId};
use futures_util::stream::BoxStream;
use std::num::NonZeroU32;

pub use policy::{Provider, Route, Task};
pub use stream::{run, run_reserved};

/// Selected by trusted configuration, never inferred from generated text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    provider: Provider,
    name: String,
}

impl Model {
    pub fn new(provider: Provider, name: impl Into<String>) -> Result<Self, Error> {
        let name = name.into();
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/@-".contains(&b))
        {
            return Err(Error::InvalidModel);
        }
        Ok(Self { provider, name })
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

// Deliberately no Debug or Serialize for the conversation or stream content.
pub enum Message {
    System(String),
    User(String),
    Assistant(String),
}

pub struct Request {
    task: Task,
    messages: Vec<Message>,
    max_output_tokens: NonZeroU32,
}

impl Request {
    pub fn task(&self) -> Task {
        self.task
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn max_output_tokens(&self) -> u32 {
        self.max_output_tokens.get()
    }

    pub fn new(task: Task, messages: Vec<Message>, max_output_tokens: u32) -> Result<Self, Error> {
        let max_output_tokens = NonZeroU32::new(max_output_tokens).ok_or(Error::InvalidRequest)?;
        if !matches!(messages.last(), Some(Message::User(_)))
            || messages.iter().any(|m| match m {
                Message::User(s) | Message::Assistant(s) | Message::System(s) => {
                    s.trim().is_empty()
                }
            })
        {
            return Err(Error::InvalidRequest);
        }
        Ok(Self {
            task,
            messages,
            max_output_tokens,
        })
    }
}

/// Counts come from the provider's final metering fields. The adapter supplies
/// the whole-won cost using trusted pricing, never by parsing response text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cost: Money,
}

pub enum Event {
    Text(String),
    Finished(Usage),
}

/// Closed error codes keep upstream bodies and credentials out of logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("선택한 AI에 연결할 수 없습니다.")]
    Unavailable,
    #[error("AI 제공자가 요청을 거절했습니다.")]
    Rejected,
    #[error("AI 응답이 완료되기 전에 연결이 끊겼습니다.")]
    Interrupted,
    #[error("AI 응답 형식을 확인할 수 없습니다.")]
    InvalidResponse,
}

pub type Response<'a> = BoxStream<'a, Result<Event, ProviderError>>;

#[async_trait]
pub trait AiProvider: Send + Sync {
    fn model(&self) -> &Model;
    /// Emit incremental text and exactly one terminal usage report.
    /// Dropping the stream must release the upstream request.
    async fn stream(&self, request: Request) -> Result<Response<'_>, ProviderError>;
}

/// Scoped by the caller after authorization. Never passed to AiProvider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub id: AiRequestId,
    pub org: OrgId,
    pub term: TermId,
    pub user: UserId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed(Usage),
    Failed(ProviderError),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("현재 소속과 작업에 허용되지 않는 요청입니다.")]
    Denied,
    #[error("이미 접수한 요청입니다.")]
    Duplicate,
    #[error("이 요청에 대해 완료할 사용 기록이 없습니다.")]
    NotPending,
    #[error("AI 사용 기록을 처리할 수 없습니다.")]
    Storage,
}

#[async_trait]
pub trait UsageLog: Send + Sync {
    /// Reserve the ID durably before starting a potentially billable call.
    async fn begin(&self, call: Call, task: Task, model: &Model) -> Result<(), RecordError>;
    async fn finish(&self, call: Call, outcome: Outcome) -> Result<(), RecordError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("모델 식별자가 올바르지 않습니다.")]
    InvalidModel,
    #[error("질문과 최대 출력 토큰 수를 확인하세요.")]
    InvalidRequest,
    #[error("이 작업에는 선택한 종류의 AI를 사용할 수 없습니다.")]
    WrongRoute,
    #[error("AI 호출을 시작하지 않았습니다. {0}")]
    Begin(#[source] RecordError),
    #[error(transparent)]
    Provider(ProviderError),
    #[error("AI 요청을 취소했습니다.")]
    Cancelled,
    /// The caller can retry recording this outcome without calling the model.
    #[error("AI 응답 처리가 끝났지만 사용 기록을 확정하지 못했습니다. {cause}")]
    Finish {
        #[source]
        cause: RecordError,
        outcome: Outcome,
    },
}

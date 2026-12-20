//! Deterministic providers run without network access, credentials or a model.
#![allow(clippy::unwrap_used)]
use ai::*;
use async_trait::async_trait;
use core_types::{AiRequestId, Money, OrgId, TermId, UserId};
use futures_util::{StreamExt, stream};
use std::{
    collections::HashSet,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

#[test]
fn all_tasks_have_distinct_keys_and_their_planned_route() {
    use Task::*;
    let mut keys = HashSet::new();
    for task in [
        QuickCheck,
        Summarize,
        Proofread,
        Classify,
        ImproveSearch,
        ReceiptOcr,
        ExtractTasks,
        FindRule,
        QuickAnswer,
    ] {
        assert_eq!(task.route(), Route::Local);
        assert!(keys.insert(task.key()));
    }
    for task in [
        ReviewDocument,
        AssessBudgetFit,
        InterpretRules,
        DraftMinutes,
        DraftDocument,
        CompareReceipt,
        Chat,
    ] {
        assert_eq!(task.route(), Route::Cloud);
        assert!(keys.insert(task.key()));
    }
    assert_eq!(keys.len(), 16);
    assert_eq!(Provider::Ollama.route(), Route::Local);
    for name in [Provider::OpenAi, Provider::Anthropic, Provider::Google] {
        assert_eq!(name.route(), Route::Cloud);
    }
}

#[test]
fn invalid_configuration_and_incomplete_turns_are_rejected() {
    for name in ["", "two models", "test\n", &"a".repeat(129)] {
        assert_eq!(Model::new(Provider::Google, name), Err(Error::InvalidModel));
    }
    for messages in [
        vec![],
        vec![Message::User(" ".into())],
        vec![Message::System("지시".into())],
        vec![Message::Assistant("답".into())],
    ] {
        assert!(matches!(
            Request::new(Task::Chat, messages, 30),
            Err(Error::InvalidRequest)
        ));
    }
    assert!(Request::new(Task::Chat, vec![Message::User("질문".into())], 0).is_err());
}

fn call() -> Call {
    Call {
        id: AiRequestId::generate(),
        org: OrgId::generate(),
        user: UserId::generate(),
        term: TermId::generate(),
    }
}

fn request(task: Task) -> Request {
    Request::new(task, vec![Message::User("이번 회의의 안건은?".into())], 128).unwrap()
}

fn usage() -> Usage {
    Usage {
        input_tokens: 31,
        output_tokens: 8,
        cost: Money::new(3).unwrap(),
    }
}

#[derive(Default)]
struct Log {
    starts: Mutex<Vec<(Call, Task, Model)>>,
    ends: Mutex<Vec<(Call, Outcome)>>,
    begin_error: Option<RecordError>,
    finish_error: Option<RecordError>,
}

#[async_trait]
impl UsageLog for Log {
    async fn begin(&self, call: Call, task: Task, model: &Model) -> Result<(), RecordError> {
        if let Some(e) = self.begin_error {
            return Err(e);
        }
        self.starts
            .lock()
            .unwrap()
            .push((call, task, model.clone()));
        Ok(())
    }

    async fn finish(&self, call: Call, outcome: Outcome) -> Result<(), RecordError> {
        if let Some(e) = self.finish_error {
            return Err(e);
        }
        self.ends.lock().unwrap().push((call, outcome));
        Ok(())
    }
}

enum Behavior {
    Reply,
    Reject,
    MissingEnd,
    Broken,
    Wait,
    Free,
}

struct Fake {
    model: Model,
    behavior: Behavior,
    invoked: AtomicUsize,
}

impl Fake {
    fn new(provider: Provider, behavior: Behavior) -> Self {
        Self {
            model: Model::new(provider, "testing/model:v1").unwrap(),
            behavior,
            invoked: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl AiProvider for Fake {
    fn model(&self) -> &Model {
        &self.model
    }

    async fn stream(&self, request: Request) -> Result<Response<'_>, ProviderError> {
        self.invoked.fetch_add(1, Ordering::Relaxed);
        assert!(matches!(request.messages(), [Message::User(_)]));
        assert_eq!(request.max_output_tokens(), 128);
        let first = Ok(Event::Text("축제 ".into()));
        let last = Ok(Event::Finished(usage()));
        let events = match self.behavior {
            Behavior::Reply => vec![first, Ok(Event::Text("준비".into())), last],
            Behavior::Reject => return Err(ProviderError::Rejected),
            Behavior::MissingEnd => vec![first],
            Behavior::Broken => vec![first, Err(ProviderError::Unavailable), last],
            Behavior::Wait => return Ok(stream::iter([first]).chain(stream::pending()).boxed()),
            Behavior::Free => vec![
                first,
                Ok(Event::Finished(Usage {
                    cost: Money::ZERO,
                    ..usage()
                })),
            ],
        };
        Ok(stream::iter(events).boxed())
    }
}

#[tokio::test]
async fn ordered_chunks_and_one_metering_report() {
    let model = Fake::new(Provider::Anthropic, Behavior::Reply);
    let log = Log::default();
    let call = call();
    let (tx, mut rx) = mpsc::channel(1);
    let (result, parts) = tokio::join!(
        run(&model, &log, call, request(Task::DraftMinutes), tx),
        async {
            let mut parts = vec![];
            while let Some(part) = rx.recv().await {
                parts.push(part);
            }
            parts
        }
    );
    assert_eq!(result, Ok(usage()));
    assert_eq!(parts, ["축제 ", "준비"]);
    assert_eq!(
        *log.starts.lock().unwrap(),
        [(call, Task::DraftMinutes, model.model.clone())]
    );
    assert_eq!(
        *log.ends.lock().unwrap(),
        [(call, Outcome::Completed(usage()))]
    );
}

#[tokio::test]
async fn no_cross_route_fallback_or_attempt_even_when_the_other_model_is_available() {
    for (task, provider) in [
        (Task::FindRule, Provider::OpenAi),
        (Task::Chat, Provider::Ollama),
        (Task::QuickAnswer, Provider::Google),
        (Task::InterpretRules, Provider::Ollama),
    ] {
        let model = Fake::new(provider, Behavior::Reply);
        let log = Log::default();
        let (tx, _rx) = mpsc::channel(2);
        assert_eq!(
            run(&model, &log, call(), request(task), tx).await,
            Err(Error::WrongRoute)
        );
        assert_eq!(model.invoked.load(Ordering::Relaxed), 0);
        assert!(log.starts.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn provider_rejection_error_and_truncated_response_are_not_successes() {
    for (behavior, expected) in [
        (Behavior::Reject, ProviderError::Rejected),
        (Behavior::MissingEnd, ProviderError::Interrupted),
        (Behavior::Broken, ProviderError::Unavailable),
    ] {
        let model = Fake::new(Provider::OpenAi, behavior);
        let log = Log::default();
        let call = call();
        let (tx, _rx) = mpsc::channel(2);
        assert_eq!(
            run(&model, &log, call, request(Task::Chat), tx).await,
            Err(Error::Provider(expected))
        );
        assert_eq!(
            *log.ends.lock().unwrap(),
            [(call, Outcome::Failed(expected))]
        );
    }
}

#[tokio::test]
async fn closing_the_consumer_stops_a_silent_upstream_after_the_first_chunk() {
    let model = Fake::new(Provider::OpenAi, Behavior::Wait);
    let log = Log::default();
    let call = call();
    let (tx, mut rx) = mpsc::channel(1);
    let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(
            run(&model, &log, call, request(Task::Chat), tx),
            async move {
                assert_eq!(rx.recv().await.as_deref(), Some("축제 "));
                drop(rx);
            }
        )
    })
    .await
    .unwrap();
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(*log.ends.lock().unwrap(), [(call, Outcome::Cancelled)]);
}

#[tokio::test]
async fn closing_before_dispatch_or_refusing_a_reservation_prevents_an_upstream_request() {
    let model = Fake::new(Provider::Google, Behavior::Reply);
    let (tx, rx) = mpsc::channel(2);
    drop(rx);
    let log = Log::default();
    assert_eq!(
        run(&model, &log, call(), request(Task::Chat), tx).await,
        Err(Error::Cancelled)
    );
    assert!(log.starts.lock().unwrap().is_empty());
    for error in [
        RecordError::Duplicate,
        RecordError::Storage,
        RecordError::Denied,
    ] {
        let log = Log {
            begin_error: Some(error),
            ..Log::default()
        };
        let (tx, _rx) = mpsc::channel(2);
        assert_eq!(
            run(&model, &log, call(), request(Task::Chat), tx).await,
            Err(Error::Begin(error))
        );
        assert!(log.ends.lock().unwrap().is_empty());
    }
    assert_eq!(model.invoked.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn a_failed_final_write_preserves_the_report_without_retrying_the_provider() {
    let model = Fake::new(Provider::Google, Behavior::Reply);
    let (tx, _rx) = mpsc::channel(2);
    let log = Log {
        finish_error: Some(RecordError::Storage),
        ..Log::default()
    };
    assert_eq!(
        run(&model, &log, call(), request(Task::Chat), tx).await,
        Err(Error::Finish {
            cause: RecordError::Storage,
            outcome: Outcome::Completed(usage())
        })
    );
    assert_eq!(model.invoked.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn a_local_reply_never_counts_as_paid_work() {
    for behavior in [Behavior::Free, Behavior::Reply] {
        let model = Fake::new(Provider::Ollama, behavior);
        let log = Log::default();
        let (tx, _rx) = mpsc::channel(2);
        let result = run(&model, &log, call(), request(Task::QuickAnswer), tx).await;
        if matches!(model.behavior, Behavior::Free) {
            assert_eq!(result.unwrap().cost, Money::ZERO);
        } else {
            assert_eq!(result, Err(Error::Provider(ProviderError::InvalidResponse)));
        }
    }
}

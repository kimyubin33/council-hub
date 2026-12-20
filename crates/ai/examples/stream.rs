//! Offline illustration of the provider contract. No HTTP, database or model.
use ai::{
    AiProvider, Call, Event, Message, Model, Outcome, Provider, ProviderError, RecordError,
    Request, Response, Task, Usage, UsageLog,
};
use async_trait::async_trait;
use core_types::{AiRequestId, Money, OrgId, TermId, UserId};
use futures_util::{StreamExt, stream};
use std::io::{self, Write};
use tokio::{
    sync::mpsc,
    time::{Duration, sleep},
};

struct ExampleModel(Model);

#[async_trait]
impl AiProvider for ExampleModel {
    fn model(&self) -> &Model {
        &self.0
    }

    async fn stream(&self, _: Request) -> Result<Response<'_>, ProviderError> {
        let parts = [
            "회의 전까지 ",
            "부스별 준비물과 ",
            "담당자를 정리해 ",
            "기획부 방에 공유해 주세요.",
        ];
        let text = stream::iter(parts).then(|part| async move {
            sleep(Duration::from_millis(220)).await;
            Ok(Event::Text(part.into()))
        });
        let usage = Usage {
            input_tokens: 24,
            output_tokens: 18,
            cost: Money::ZERO,
        };
        Ok(text
            .chain(stream::iter([Ok(Event::Finished(usage))]))
            .boxed())
    }
}

struct PreviewLog;

#[async_trait]
impl UsageLog for PreviewLog {
    async fn begin(&self, _: Call, task: Task, model: &Model) -> Result<(), RecordError> {
        println!("자체 AI 모의 실행 · {} · {}", model.name(), task.key());
        Ok(())
    }

    async fn finish(&self, _: Call, _: Outcome) -> Result<(), RecordError> {
        Ok(())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("고정 예시를 재생합니다. 외부 호출이나 사용 기록 저장은 없습니다.");
    let model = ExampleModel(Model::new(Provider::Ollama, "demo-local")?);
    let call = Call {
        id: AiRequestId::generate(),
        org: OrgId::generate(),
        user: UserId::generate(),
        term: TermId::generate(),
    };
    let request = Request::new(
        Task::QuickAnswer,
        vec![Message::User("회의 전에 무엇을 준비해야 해?".into())],
        64,
    )?;
    let (tx, mut rx) = mpsc::channel(1);
    let (result, output) = tokio::join!(
        ai::run(&model, &PreviewLog, call, request, tx),
        async move {
            while let Some(part) = rx.recv().await {
                print!("{part}");
                io::stdout().flush()?;
            }
            io::Result::Ok(())
        }
    );
    output?;
    let u = result?;
    println!(
        "\n예시 사용량 · 입력 {}토큰 · 출력 {}토큰 · {}원",
        u.input_tokens,
        u.output_tokens,
        u.cost.won()
    );
    Ok(())
}

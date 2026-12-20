//! Device setup is independent of the account preference. A diagnostic sends
//! only the fixed sample below, never a workspace message or a credential.
use ai::{
    AiProvider, Event, Message, Request, Task,
    ollama::{Ollama, State, Variant},
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Mutex};
use tauri::Manager;
use tokio::sync::oneshot;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Status,
    Select { model: Variant },
    Pull { model: Variant },
    Cancel,
    Test { model: Variant },
}

struct Transfer {
    cancel: Option<oneshot::Sender<()>>,
    percent: Option<u8>,
}

#[derive(Default)]
pub struct Setup {
    job: Mutex<Option<Transfer>>,
}

const BUSY: &str = "모델을 받고 있습니다. 완료하거나 중단한 후 다시 시도하세요.";
const CONFIG: &str = "이 기기의 모델 설정을 읽거나 저장할 수 없습니다.";
const CHANGED: &str = "선택한 모델이 변경되었습니다. 다시 확인하세요.";

pub(crate) fn read_model(path: &Path) -> Result<Variant, &'static str> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| CONFIG),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Variant::default()),
        Err(_) => Err(CONFIG),
    }
}
fn store_model(path: &Path, model: Variant) -> Result<(), &'static str> {
    fs::create_dir_all(path.parent().ok_or(CONFIG)?).map_err(|_| CONFIG)?;
    fs::write(path, serde_json::to_vec(&model).map_err(|_| CONFIG)?).map_err(|_| CONFIG)
}

async fn inspect(ai: &Ollama, model: Variant) -> Value {
    let state = match ai.state().await {
        Ok(State::Ready) => "ready",
        Ok(State::Missing) => "missing",
        Err(ai::ProviderError::Unavailable) => "offline",
        Err(_) => "invalid",
    };
    json!({"model":model,"state":state})
}

async fn diagnostic(ai: &Ollama) -> Result<Value, &'static str> {
    const BAD: &str = "예시 응답을 확인할 수 없습니다. 모델과 사용 가능한 메모리를 확인하세요.";
    let request = Request::new(
        Task::QuickCheck,
        vec![Message::User(
            "예시 공지입니다. 회의 장소는 학생회관입니다.\n질문: 회의 장소는 어디인가요?".into(),
        )],
        96,
    )
    .map_err(|_| BAD)?;
    let mut stream = ai.stream(request).await.map_err(|_| BAD)?;
    let mut answer = String::new();
    while let Some(event) = stream.next().await {
        match event.map_err(|_| BAD)? {
            Event::Text(t) => answer.push_str(&t),
            Event::Finished(usage) if answer.contains("학생회관") => {
                return Ok(json!({"verified":true,"tokens":usage.output_tokens}));
            }
            _ => return Err(BAD),
        }
    }
    Err(BAD)
}

impl Setup {
    fn prepare(
        &self,
        path: &Path,
        action: &Action,
    ) -> Result<(Variant, Option<oneshot::Receiver<()>>), &'static str> {
        let mut job = self.job.lock().map_err(|_| BUSY)?;
        if job.is_some() {
            return Err(BUSY);
        }
        if let Action::Select { model } = action {
            store_model(path, *model)?;
            return Ok((*model, None));
        }
        let saved = read_model(path)?;
        if let Action::Pull { model } | Action::Test { model } = action
            && *model != saved
        {
            return Err(CHANGED);
        }
        if matches!(action, Action::Pull { .. }) {
            let (tx, rx) = oneshot::channel();
            *job = Some(Transfer {
                cancel: Some(tx),
                percent: None,
            });
            return Ok((saved, Some(rx)));
        }
        Ok((saved, None))
    }
    fn progress(&self, path: &Path, cancel: bool) -> Result<Option<Value>, &'static str> {
        let mut job = self.job.lock().map_err(|_| BUSY)?;
        let Some(running) = job.as_mut() else {
            return Ok(None);
        };
        if cancel && let Some(signal) = running.cancel.take() {
            let _ = signal.send(());
        }
        Ok(Some(
            json!({"model":read_model(path)?,"state":"pulling","percent":running.percent}),
        ))
    }
    async fn run(&self, path: &Path, action: Action) -> Result<Value, &'static str> {
        if matches!(action, Action::Status | Action::Cancel)
            && let Some(view) = self.progress(path, matches!(action, Action::Cancel))?
        {
            return Ok(view);
        }
        let (model, cancel) = self.prepare(path, &action)?;
        let ai = Ollama::new(model).map_err(|_| "Ollama 연결을 준비할 수 없습니다.");
        if let Some(cancel) = cancel {
            let result = async {
                let provider = ai?;
                let transfer = provider.pull(|percent| {
                    if let Ok(mut job) = self.job.lock() && let Some(t) = job.as_mut() {
                        t.percent = percent;
                    }
                });
                tokio::select! {
                    biased;
                    _ = cancel => Err("모델 받기를 중단했습니다. 필요할 때 다시 받을 수 있습니다."),
                    result = transfer => result
                        .map(|()| json!({"model":model, "state":"ready"}))
                        .map_err(|_| "모델을 받지 못했습니다. 네트워크와 디스크 여유 공간을 확인하세요."),
                }
            }.await;
            *self.job.lock().map_err(|_| BUSY)? = None;
            return result;
        }
        let provider = ai?;
        if matches!(action, Action::Test { .. }) {
            return diagnostic(&provider).await;
        }
        Ok(inspect(&provider, model).await)
    }
}

#[tauri::command]
pub async fn local_ai(
    window: tauri::Window,
    setup: tauri::State<'_, Setup>,
    request: Action,
) -> Result<Value, &'static str> {
    if window.label() != "main" {
        return Err("기본 창에서 실행하세요.");
    }
    let path = window
        .app_handle()
        .path()
        .app_config_dir()
        .map_err(|_| CONFIG)?
        .join("local-model.json");
    setup.run(&path, request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_selection_and_download_lock() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "council-model-{}.json",
            core_types::AiRequestId::generate()
        ));
        let setup = Setup::default();
        assert_eq!(read_model(&path)?, Variant::E4b);
        setup.prepare(
            &path,
            &Action::Select {
                model: Variant::E2b,
            },
        )?;
        assert_eq!(read_model(&path)?, Variant::E2b);
        assert!(matches!(
            setup.prepare(
                &path,
                &Action::Pull {
                    model: Variant::E4b
                }
            ),
            Err(CHANGED)
        ));
        let (_, rx) = setup.prepare(
            &path,
            &Action::Pull {
                model: Variant::E2b,
            },
        )?;
        assert!(matches!(
            setup.prepare(
                &path,
                &Action::Select {
                    model: Variant::E4b
                }
            ),
            Err(BUSY)
        ));
        assert!(matches!(
            setup.prepare(
                &path,
                &Action::Pull {
                    model: Variant::E2b
                }
            ),
            Err(BUSY)
        ));
        assert!(setup.progress(&path, true)?.is_some());
        rx.ok_or(BUSY)?.try_recv()?;
        fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn webview_cannot_supply_chat_or_external_endpoint() {
        for r in [
            json!({"action":"chat","text":"hello"}),
            json!({"action":"select","model":"gemma4:cloud"}),
            json!({"action":"pull","model":"e4b","url":"https://example.org"}),
        ] {
            assert!(serde_json::from_value::<Action>(r).is_err());
        }
    }
    #[tokio::test]
    #[ignore = "uses the Ollama registry to download or refresh E2B"]
    async fn real_model_pull() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "council-pull-{}.json",
            core_types::AiRequestId::generate()
        ));
        let setup = Setup::default();
        let model = Variant::E2b;
        let result = async {
            setup.run(&path, Action::Select { model }).await?;
            setup.run(&path, Action::Pull { model }).await?;
            setup.run(&path, Action::Status).await
        }
        .await;
        fs::remove_file(path)?;
        let status = result?;
        assert_eq!(status["state"], "ready");
        assert_eq!(status["model"], "e2b");
        Ok(())
    }
    #[tokio::test]
    #[ignore = "requires a local Ollama server with both Gemma 4 variants installed"]
    async fn real_diagnostics() -> Result<(), &'static str> {
        for variant in [Variant::E2b, Variant::E4b] {
            let provider = Ollama::new(variant).map_err(|_| CONFIG)?;
            assert_eq!(diagnostic(&provider).await?["verified"], true);
        }
        Ok(())
    }
}

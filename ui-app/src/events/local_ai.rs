use super::*;
use crate::local_ai::panel;
thread_local! {
    static REVISION:Cell<u64>=const {Cell::new(0)};
}

fn current(id: u64) -> bool {
    REVISION.get() == id && dialog().open() && document().get_element_by_id("la-host").is_some()
}
async fn call(request: Value) -> Result<Value, String> {
    api::call("local_ai", json!({"request":request})).await
}
async fn refresh(id: u64, note: &str) {
    let mut last = None;
    while current(id) {
        let result = call(json!({"action":"status"})).await;
        if !current(id) {
            return;
        }
        let state = match result {
            Ok(v) => v,
            Err(e) => {
                by("la-host").set_inner_html(&panel(&Value::Null, &e));
                return;
            }
        };
        let pending = state["state"] == "pulling";
        if last.as_ref() != Some(&state) {
            if pending && last.is_some() {
                // Leave the stop button focused during progress updates.
                if let Some(bar) = document()
                    .query_selector("#la-host progress")
                    .ok()
                    .flatten()
                {
                    if let Some(percent) = state["percent"].as_u64() {
                        let _ = bar.set_attribute("value", &percent.to_string());
                    } else {
                        let _ = bar.remove_attribute("value");
                    }
                }
                if let Some(text) = document()
                    .query_selector("#la-host [role=status]")
                    .ok()
                    .flatten()
                {
                    let label = state["percent"]
                        .as_u64()
                        .map_or_else(|| "파일 확인 중".into(), |p| format!("현재 파일 {p}%"));
                    text.set_text_content(Some(&format!("모델 받는 중 · {label}")));
                }
            } else {
                by("la-host").set_inner_html(&panel(&state, note));
            }
        }
        if !pending {
            return;
        }
        last = Some(state);
        let delay = js_sys::Promise::new(&mut |resolve, _| {
            let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 750);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(delay).await;
    }
}

pub(super) fn action(button: &str) {
    if !by("shell").class_list().contains("local-ai") {
        return;
    }
    if button == "la-open" {
        popup("자체 AI 설정",r#"<div class="hb-dialog"><div id="la-host"></div><small>업무 자료는 사용하지 않습니다. 계정의 사용 여부는 내 설정에서 따로 저장하세요.</small></div>"#.into());
    }
    let id = REVISION.get().wrapping_add(1);
    REVISION.set(id);
    if !current(id) {
        return;
    }
    let request = match button {
        "la-open" | "la-expand" | "la-refresh" => json!({"action":"status"}),
        "la-e4b" | "la-e2b" => json!({"action":"select","model":&button[3..]}),
        "la-test-e4b" | "la-test-e2b" => json!({"action":"test","model":&button[8..]}),
        "la-pull-e4b" | "la-pull-e2b" => json!({"action":"pull","model":&button[8..]}),
        "la-cancel" => json!({"action":"cancel"}),
        _ => return,
    };
    let action = request["action"].as_str().unwrap_or_default().to_owned();
    label(
        "la-host",
        match action.as_str() {
            "test" => "예시 공지에 답하는 중입니다. 처음에는 모델 준비에 시간이 걸립니다.",
            "pull" => "모델 받기를 시작합니다.",
            _ => "Ollama와 모델을 확인하고 있습니다.",
        },
    );
    if action == "pull" {
        spawn_local(async move {
            let delay = js_sys::Promise::new(&mut |resolve, _| {
                let _ =
                    window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 400);
            });
            let _ = wasm_bindgen_futures::JsFuture::from(delay).await;
            refresh(id, "").await;
        });
    }
    spawn_local(async move {
        if action == "status" {
            refresh(id, "").await;
            return;
        }
        let result = call(request).await;
        if !current(id) {
            return;
        }
        let next = id.wrapping_add(1);
        REVISION.set(next);
        let note = match result {
            Ok(v) if v["verified"] == true => {
                "예시 답변에서 회의 장소 ‘학생회관’을 확인했습니다.".to_owned()
            }
            Ok(_) if action == "select" => "이 PC에 모델 선택을 저장했습니다.".to_owned(),
            Ok(_) if action == "cancel" => "중단을 요청했습니다.".to_owned(),
            Ok(_) => "모델을 받았습니다.".to_owned(),
            Err(e) => e,
        };
        refresh(next, &note).await;
    });
}

use crate::view::plain;
use serde_json::Value;

pub const OPEN: &str =
    r#"<div class="la-launch la-desktop"><button id="la-open">이 PC의 모델 설정</button></div>"#;

pub fn panel(status: &Value, note: &str) -> String {
    let small = status["model"] == "e2b";
    let (model, size) = if small {
        ("E2B", "4.6")
    } else {
        ("E4B", "6.6")
    };
    let mut s = String::from(
        r#"<section class="la-box" aria-label="이 PC의 자체 AI"><b>Gemma 4 · 이 PC에서 실행</b>"#,
    );
    if status["state"] == "pulling" {
        let percent = status["percent"].as_u64().filter(|p| *p <= 100);
        let bar = percent.map_or_else(String::new, |p| format!(r#"value="{p}""#));
        let label = percent.map_or_else(
            || "모델을 준비하고 있습니다.".to_owned(),
            |p| format!("현재 파일 {p}%"),
        );
        s += &format!(
            r#"<p role="status">{model} 받는 중 · {label}</p><progress aria-label="현재 파일" max="100" {bar}></progress><p><small>여러 파일을 차례로 받습니다. 창을 닫아도 앱이 켜져 있으면 계속 진행합니다.</small></p><button id="la-cancel">받기 중단</button></section>"#
        );
        return s;
    }
    s += &format!(
        r#"<p><small>모델을 누르면 선택이 저장됩니다. 메모리가 8GB 이하라면 E2B를 권장합니다.</small></p>
    <div class="hb-times"><button id="la-e4b" aria-pressed="{}">E4B · 기본</button><button id="la-e2b" aria-pressed="{small}">E2B · 경량</button></div>"#,
        !small
    );
    let key = if small { "e2b" } else { "e4b" };
    match status["state"].as_str() {
        Some("ready") => {
            s += &format!(
                r#"<p role="status">{model} 사용 준비 완료</p><small>연결 시험에는 회의 장소를 묻는 예시만 사용합니다. 첫 실행은 몇 분 걸릴 수 있습니다.</small><p><button id="la-test-{key}" class="primary">예시로 응답 확인</button></p>"#
            );
        }
        Some("missing") => {
            s += &format!(
                r#"<p role="status">Ollama 연결됨 · {model} 모델이 없습니다.</p><small>인터넷으로 약 {size}GB를 받습니다. 저장 공간과 데이터 요금을 확인하세요.</small><p><button id="la-pull-{key}" class="primary">{model} 받기 · 약 {size}GB</button></p>"#
            );
        }
        Some("offline") => {
            s += r#"<p role="status">Ollama에 연결할 수 없습니다.</p><p>설치되어 있다면 Ollama를 실행하세요. 처음이라면 아래 주소를 브라우저에서 열고 운영체제에 맞는 설치 파일을 받아 실행하세요.</p><code>https://ollama.com/download</code><p>실행 후 다시 확인을 누르면 모델을 받을 수 있습니다.</p>"#;
        }
        _ => {
            s += r#"<p role="alert">로컬 모델을 확인하지 못했습니다. Ollama 버전과 설치한 모델을 확인하세요. 원격 모델은 사용할 수 없습니다.</p>"#
        }
    }
    if !note.is_empty() {
        s += &format!(r#"<p role="status">{}</p>"#, plain(note));
    }
    s += r#"<div class="hb-times"><button id="la-refresh">다시 확인</button><small>클라우드로 자동 전환하지 않습니다.</small></div></section>"#;
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn status_only_shows_applicable_controls() {
        let offline = panel(&json!({"state":"offline"}), "");
        assert!(OPEN.contains("la-open") && offline.contains("ollama.com/download"));
        assert!(!offline.contains("la-pull-"));
        let missing = panel(&json!({"state":"missing","model":"e2b"}), "");
        assert!(
            missing.contains("la-pull-e2b")
                && missing.contains("4.6GB")
                && !missing.contains("la-test-")
        );
        let ready = panel(&json!({"state":"ready","model":"e4b"}), "<error>");
        assert!(
            ready.contains("la-test-e4b")
                && !ready.contains("la-pull-")
                && !ready.contains("<error>")
        );
        let progress = panel(&json!({"state":"pulling","percent":29}), "");
        assert!(
            progress.contains("29%")
                && progress.contains("la-cancel")
                && !progress.contains("la-e4b")
        );
    }
}

use super::*;

thread_local! {
    static VERSION:RefCell<String>=const{RefCell::new(String::new())};
    static ENABLED:Cell<bool>=const{Cell::new(false)};
    static REQUEST_ID:Cell<u64>=const{Cell::new(0)};
}

pub(super) fn configure(info: &Value) {
    VERSION.set(info["version"].as_str().unwrap_or_default().to_owned());
    ENABLED.set(info["updater"] == true);
}

pub(super) fn help() {
    let version = VERSION.with_borrow(|v| crate::view::plain(v));
    let mut html = String::from("<h3>학생회 업무실</h3>");
    if ENABLED.get() {
        html += &format!(
            r#"<section class="app-update" aria-label="앱 업데이트"><div class="row"><small>현재 버전 {version}</small><button id="update-check" hidden>새 버전 확인</button></div><p role="status" id="update-info">업데이트 상태를 확인하고 있습니다.</p></section>"#
        );
    } else if !version.is_empty() {
        html += &format!("<p>현재 버전 {version}</p>");
    }
    if cfg!(feature = "mobile") {
        html += "<p>Android 개발판입니다. 체험 모드에서는 가상 계정으로 화면을 둘러볼 수 있습니다.</p><p>학생회 서버에 연결하려면 해당 학생회용으로 설정된 앱과 초대받은 계정이 필요합니다.</p><p>규율은 원문으로 검색할 수 있습니다. 결재 승인은 생체 인증이나 기기 잠금 확인 후 진행합니다.</p>";
    } else {
        html += r#"<p>가입은 초대 링크로 진행합니다. 체험 모드에서는 가상 계정으로 화면을 둘러볼 수 있습니다.</p><p>시험 서버를 사용하려면 실행 전에 COUNCIL_SERVER_URL과 COUNCIL_ORG_ID를 설정하세요.</p><hr><p>Ctrl / ⌘ + 1~7　주 메뉴 이동</p><p>Ctrl / ⌘ + K　검색</p><p>Ctrl / ⌘ + /　패널 전환</p><p>Esc　창 안의 상세 화면 닫기</p>"#;
    }
    popup("도움말", html);
    if ENABLED.get() {
        refresh(false);
    }
}

pub(super) fn refresh(check: bool) {
    let id = REQUEST_ID.get().wrapping_add(1);
    REQUEST_ID.set(id);
    let current = move || {
        REQUEST_ID.get() == id
            && dialog().open()
            && document().get_element_by_id("update-info").is_some()
    };
    if !current() {
        return;
    }
    visible("update-check", false);
    spawn_local(async move {
        let mut request = check;
        while current() {
            let status = api::call("update_status", json!({"check":request}))
                .await
                .unwrap_or_default();
            if !current() {
                return;
            }
            request = false;
            let state = status["state"].as_str().unwrap_or_default();
            let message = match state {
                "portable" => "자동 업데이트는 Windows 설치형에서 사용할 수 있습니다.",
                "in_use" => {
                    "다른 창에서 업데이트를 관리 중입니다. 모든 창을 닫고 다시 실행하면 준비된 버전을 적용합니다."
                }
                "checking" => "새 정식 버전을 확인하고 있습니다.",
                "downloading" => {
                    "새 버전을 내려받아 서명을 확인하고 있습니다. 작업을 계속해도 됩니다."
                }
                "current" => {
                    "현재 버전보다 새로운 정식 버전이 없습니다. 새 버전이 나오면 자동으로 받습니다."
                }
                "no_release" => {
                    "현재 받을 수 있는 정식 버전 정보가 없습니다. 앱이 자동으로 다시 확인합니다."
                }
                "ready" => {
                    let version = status["version"].as_str().unwrap_or_default();
                    label(
                        "update-info",
                        &format!(
                            "{version} 버전이 준비됐습니다. 작업을 저장하고 앱을 닫으면 다음 실행 시 자동으로 설치됩니다."
                        ),
                    );
                    return;
                }
                _ => {
                    "업데이트를 확인하거나 준비하지 못했습니다. 기존 버전을 계속 사용할 수 있습니다."
                }
            };
            label("update-info", message);
            if !matches!(state, "checking" | "downloading") {
                visible("update-check", !matches!(state, "portable" | "in_use"));
                return;
            }
            let delay = js_sys::Promise::new(&mut |resolve, _| {
                let _ =
                    window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 900);
            });
            let _ = wasm_bindgen_futures::JsFuture::from(delay).await;
        }
    });
}

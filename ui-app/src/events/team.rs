//! The pre-membership screen has no workspace, room data or session.
use super::*;
use crate::meeting::{esc, raw, rows};
use web_sys::HtmlSelectElement;

thread_local! {
    static STATUS:RefCell<Value>=const{RefCell::new(Value::Null)};
}
pub(super) fn clear() {
    STATUS.set(Value::Null);
    by("team-join").set_text_content(None);
    visible("team-join", false);
    label("back", "로그인으로 돌아가기");
}
pub(super) fn active() -> bool {
    !by("team-join").hidden()
}
pub(super) fn reason(key: &str) -> &'static str {
    match key {
        "roster" => "공식 명단과 이름 또는 이메일이 다릅니다.",
        "department" => "신청 부서를 다시 확인해 주세요.",
        "capacity" => "신청한 부서에 빈자리가 없습니다.",
        "duplicate" => "기존 계정이나 신청 내역을 확인해 주세요.",
        _ => "등록 담당자에게 확인해 주세요.",
    }
}
pub(super) fn render(mut v: Value) {
    let setup = v["state"] == "setup";
    second_factor(setup);
    class("login", "enrolling", true);
    for id in ["google-login", "demo", "credentials"] {
        visible(id, false);
    }
    visible("back", true);
    label("back", "로그아웃");
    visible("team-join", true);
    let mut body = format!(
        r#"<div class="join-identity"><strong>{}</strong><span>{}</span></div>"#,
        esc(&v["term"]),
        esc(&v["email"])
    );
    let dept = esc(&v["department"]);
    let (title, info, submit) = match raw(&v["state"]) {
        "pending" => {
            body += &format!(
                r#"<p class="join-summary">{} · {dept}장 신청</p><small>신청 만료 {} (한국 시간)</small>
            <button type="button" class="text-button" id="join-cancel">신청 취소</button>
            <div id="join-ask" hidden><p>신청을 취소할까요? 다시 신청할 수 있습니다.</p>
            <button type="button" class="text-button" id="join-keep">신청 유지</button>
            <button type="button" class="text-button" id="join-confirm">취소 확정</button></div>"#,
                esc(&v["name"]),
                esc(&v["expires"])
            );
            (
                "가입 승인 대기",
                "학회장 또는 부학회장 한 명이 확인하면 가입이 완료됩니다.",
                "상태 새로고침",
            )
        }
        "approved" => {
            body += &format!(
                r#"<p class="join-summary">{} · {dept}장</p>"#,
                esc(&v["name"])
            );
            if v["role"] == "TREASURER" {
                (
                    "가입 승인 완료",
                    "총무부장은 인증 앱을 등록한 후 업무실을 이용할 수 있습니다.",
                    "인증 앱 등록",
                )
            } else {
                (
                    "가입 승인 완료",
                    "배정된 부서와 직책을 확인하세요.",
                    "업무실 열기",
                )
            }
        }
        "setup" => {
            body += &format!(
                r#"<p>인증 앱에서 설정 키를 직접 입력하세요. 이 키를 공유하지 마세요.</p><code id="join-secret">{}</code>"#,
                esc(&v["setup_key"])
            );
            (
                "총무부장 2단계 인증",
                "등록한 인증 앱에 표시된 6자리 번호를 입력하세요.",
                "인증하고 업무실 열기",
            )
        }
        "new" | "cancelled" | "expired" | "rejected" => {
            let title = match raw(&v["state"]) {
                "cancelled" => "신청 취소 완료",
                "expired" => "신청 기간 만료",
                "rejected" => {
                    body += &format!(
                        r#"<p class="join-reason">반려 사유 · {}</p>"#,
                        reason(raw(&v["reason"]))
                    );
                    "가입 신청 반려"
                }
                _ => "팀원 가입 신청",
            };
            body += &format!(
                r#"<label for="join-name">이름</label><div class="field"><input id="join-name" maxlength="80" autocomplete="off" placeholder="공식 명단에 있는 이름" value="{}"></div>
             <label for="join-dept">신청 부서</label><select id="join-dept"><option value="">부서를 선택하세요</option>"#,
                esc(&v["name"])
            );
            for d in rows(&v["departments"]) {
                body += &format!(
                    r#"<option value="{}" {}>{} · {}장</option>"#,
                    esc(&d["id"]),
                    if d["id"] == v["department_id"] {
                        "selected"
                    } else {
                        ""
                    },
                    esc(&d["name"]),
                    esc(&d["name"])
                );
            }
            body += r#"</select><label id="join-consent-row"><input type="checkbox" id="join-consent">가입 심사와 소속 관리에 이름, Google 계정 식별자, 이메일과 신청 부서를 사용하는 데 동의합니다.</label>"#;
            (
                title,
                "임원 한 명이 승인하면 가입이 확정됩니다.",
                if v["state"] == "new" {
                    "가입 신청하기"
                } else {
                    "다시 신청하기"
                },
            )
        }
        _ => {
            second_factor(false);
            notice("login-error", "신청 상태를 확인하지 못했습니다.");
            return;
        }
    };
    label("login-title", title);
    label("login-desc", info);
    label("submit", submit);
    by("team-join").set_inner_html(&body);
    if setup {
        focus("code");
    }
    v["setup_key"] = Value::Null;
    STATUS.set(v);
    let epoch = ENROLLMENT.get();
    let ttl = STATUS.with_borrow(|v| v["expires_in"].as_u64().unwrap_or(600).clamp(1, 600)) as i32;
    spawn_local(async move {
        let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::new(&mut |ok, _| {
            let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&ok, ttl * 1000);
        }))
        .await;
        if setup && ENROLLMENT.get() == epoch {
            label("join-secret", "");
        }
        while BUSY.get() && ENROLLMENT.get() == epoch {
            let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::new(&mut |ok, _| {
                let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&ok, 250);
            }))
            .await;
        }
        if ENROLLMENT.get() == epoch {
            expired_ticket();
        }
    });
}

pub(super) fn expired_ticket() {
    cancel_google();
    second_factor(false);
    notice(
        "login-error",
        "신청 확인 시간이 지났습니다. 같은 Google 계정으로 다시 로그인하세요.",
    );
}
fn send(request: Value) {
    authenticate(json!({"step":"team","request":request}));
}
pub(super) fn submit() {
    let state = STATUS.with_borrow(|s| s.clone());
    let request = match raw(&state["state"]) {
        "pending" => json!({"action":"mine"}),
        "approved" => json!({"action":"finish"}),
        "setup" => {
            let code = input("code").value();
            if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
                return notice("login-error", "인증번호는 숫자 6자리입니다.");
            }
            input("code").set_value("");
            json!({"action":"finish","code":code})
        }
        _ => {
            let name = input("join-name").value();
            let department = by("join-dept")
                .unchecked_into::<HtmlSelectElement>()
                .value();
            if name.trim().is_empty() {
                return notice("login-error", "이름을 입력하세요.");
            }
            if department.is_empty() {
                return notice("login-error", "신청 부서를 선택하세요.");
            }
            if !input("join-consent").checked() {
                return notice("login-error", "정보 사용 동의를 확인하세요.");
            }
            json!({"action":"apply","name":name.trim(),"department_id":department,
                "consent":true,"consent_version":state["consent_version"]})
        }
    };
    send(request);
}
pub(super) fn action(id: &str) {
    if !active() || BUSY.get() || !STATUS.with_borrow(|s| s["state"] == "pending") {
        return;
    }
    match id {
        "join-keep" | "join-cancel" => {
            visible("join-ask", id == "join-cancel");
            visible("join-cancel", id != "join-cancel");
        }
        "join-confirm" => {
            send(json!({"action":"cancel","id":STATUS.with_borrow(|s|s["id"].clone())}))
        }
        _ => {}
    }
}

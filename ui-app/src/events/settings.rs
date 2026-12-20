//! A settings dialog never replaces the current review or a pending autosave.
use super::*;
use crate::settings::Settings;

#[derive(Default)]
struct Panel {
    data: Option<Settings>,
    index: Option<usize>,
    request: Option<Value>,
    sending: bool,
}
thread_local! {
    static PANEL:RefCell<Panel>=RefCell::default();
    static GENERATION:Cell<u64>=const{Cell::new(0)};
}

pub(super) fn reset() {
    GENERATION.set(GENERATION.get().wrapping_add(1));
    PANEL.set(Panel::default());
}

pub(super) fn bind() {
    listen(&dialog(), "cancel", |e| {
        if PANEL.with_borrow(|p| p.sending) {
            e.prevent_default();
        }
    });
}

fn show(title: &str, body: String) {
    popup(title, body);
    by("modal").set_scroll_top(0);
}

fn overview(sent: bool) {
    PANEL.with_borrow_mut(|p| {
        p.request = None;
        p.index = None;
        if let Some(data) = &p.data {
            show("운영 설정", data.view(sent));
        }
    });
}

fn edit(i: usize) {
    PANEL.with_borrow_mut(|p| {
        let Some(data) = p.data.as_ref().filter(|d| d.can_request) else {
            return;
        };
        let Some(field) = data.settings.get(i).filter(|s| !s.pending) else {
            return;
        };
        p.index = Some(i);
        show("설정 변경 요청", field.form());
        if let Some(request) = p.request.take() {
            input("policy-value").set_value(&request["body"]["value"].to_string());
            by("policy-reason")
                .unchecked_into::<web_sys::HtmlTextAreaElement>()
                .set_value(request["body"]["reason"].as_str().unwrap_or_default());
        }
        focus("policy-value");
    });
}

fn preview() {
    PANEL.with_borrow_mut(|p| {
        let Some(field) = p.index.and_then(|i| p.data.as_ref()?.settings.get(i)) else {
            return;
        };
        let reason = by("policy-reason")
            .unchecked_into::<web_sys::HtmlTextAreaElement>()
            .value();
        match field.proposal(&input("policy-value").value(), &reason) {
            Ok((body, html)) => {
                let Some(key) = reviews::request_key() else {
                    notice("policy-error", "요청 번호를 만들 수 없습니다.");
                    return;
                };
                p.request = Some(json!({"action":"propose","body":body,"key":key}));
                show("변경 요청 확인", html);
            }
            Err(e) => notice("policy-error", &e),
        }
    });
}

fn transfer(term: TermId, send: bool) {
    let job = PANEL.with_borrow_mut(|p| {
        if p.sending {
            return None;
        }
        let job = if send {
            p.request.clone()?
        } else {
            json!({"action":"settings"})
        };
        p.sending = send;
        Some(job)
    });
    let Some(job) = job else {
        return;
    };
    let generation = GENERATION.get().wrapping_add(1);
    GENERATION.set(generation);
    let status = if send {
        "결재를 요청하고 있습니다."
    } else {
        "현재 설정을 확인하고 있습니다."
    };
    show(
        "운영 설정",
        format!(r#"<p id="policy" role="status">{status}</p>"#),
    );
    spawn_local(async move {
        let mut result = api::call("documents", json!({"termId":term,"request":job})).await;
        if GENERATION.get() != generation {
            return;
        }
        let sent = send && result.is_ok();
        if sent {
            result = api::call(
                "documents",
                json!({"termId":term,"request":{"action":"settings"}}),
            )
            .await;
        }
        if GENERATION.get() != generation {
            return;
        }
        PANEL.with_borrow_mut(|p| p.sending = false);
        if !dialog().open() || document().get_element_by_id("policy").is_none() {
            return;
        }
        let error = match result {
            Ok(data) => match serde_json::from_value::<Settings>(data) {
                Ok(state) => {
                    PANEL.with_borrow_mut(|p| p.data = Some(state));
                    overview(sent);
                    return;
                }
                Err(_) => "응답을 확인할 수 없습니다.".to_owned(),
            },
            Err(e) if e == "SESSION_EXPIRED" => {
                expired();
                return;
            }
            Err(e)
                if e == "ACCESS_REVOKED" || e == "DOCUMENT_CONFLICT" || e == "INVALID_DOCUMENT" =>
            {
                show("운영 설정",r#"<p id="policy" role="alert">적용 값이나 권한이 바뀌었거나 이미 검토 중입니다. 대행 여부와 최신 설정값을 확인해 주세요.</p>
                    <button id="settings-refresh">다시 확인</button>"#.into());
                return;
            }
            Err(e) => e,
        };
        let retry = if send && !sent {
            "settings-send"
        } else {
            "settings-refresh"
        };
        let message = if sent {
            "요청이 제출됐습니다. 목록을 다시 확인해 주세요.".to_owned()
        } else {
            crate::view::plain(&error)
        };
        show(
            "운영 설정",
            format!(
                r#"<p id="policy" role="alert">{message}</p><button id="{retry}">다시 시도</button>"#
            ),
        );
    });
}

pub(super) fn handle(id: &str, term: TermId) -> bool {
    if PANEL.with_borrow(|p| p.sending) && matches!(id, "close" | "dismiss") {
        return true;
    }
    if let Some(i) = id
        .strip_prefix("settings-field-")
        .and_then(|s| s.parse::<usize>().ok())
    {
        edit(i);
        return true;
    }
    match id {
        "settings-open" | "settings-account" | "settings-refresh" => {
            reset();
            transfer(term, false);
        }
        "settings-back" => overview(false),
        "settings-edit" => {
            if let Some(i) = PANEL.with_borrow(|p| p.index) {
                edit(i);
            }
        }
        "settings-check" => preview(),
        "settings-send" => transfer(term, true),
        _ => return false,
    }
    true
}

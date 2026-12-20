//! Independent probes never replace a document editor or a new session.
use super::*;
use wasm_bindgen::closure::Closure;
thread_local! {
    static EPOCH:Cell<u64>=const{Cell::new(0)};
    static CHECKING:Cell<bool>=const{Cell::new(false)};
    static OFFLINE:Cell<bool>=const{Cell::new(false)};
    static DRAFTS:Cell<usize>=const{Cell::new(0)};
    static CONFIRM:RefCell<Option<String>>=const{RefCell::new(None)};
}
pub(super) fn offline() -> bool {
    OFFLINE.get()
}
pub(super) fn count(n: usize) {
    DRAFTS.set(n);
}
pub(super) fn reset() {
    EPOCH.set(EPOCH.get().wrapping_add(1));
    OFFLINE.set(false);
    DRAFTS.set(0);
    CHECKING.set(false);
    CONFIRM.set(None);
    class("shell", "disconnected-mode", false);
    visible("sync-strip", false);
}
fn strip(text: &str) {
    label("sync-message", text);
    visible("sync-strip", true);
    visible("sync-now", offline());
    visible("sync-hide", !offline());
}
fn apply(data: Value, force: bool) {
    let Some(offline) = data["offline"].as_bool() else {
        return;
    };
    let before = OFFLINE.replace(offline);
    class("shell", "disconnected-mode", offline);
    count(data["drafts"].as_u64().unwrap_or_default() as usize);
    if offline {
        if !before {
            reviews::disconnected();
            precheck::sync(true, None);
        }
        let saved = data["saved_at"].as_u64().map(crate::reviews::date);
        let info = if data["available"] == false {
            "기기 저장소를 열 수 없습니다.".into()
        } else if let Some(at) = saved {
            format!("최근에 읽은 저장본 {at} · 제출과 결재 중지")
        } else {
            "저장된 자료 열람과 서류 초안 작성만 가능합니다.".into()
        };
        strip(&format!("오프라인　{info}"));
    } else if before || data["reconnected"] == true {
        let n = data["synced"].as_u64().unwrap_or(0);
        strip(&format!(
            "연결 복구　최근 조회 {n}건 동기화 · 기기 초안은 확인 후 서버에 저장하세요."
        ));
        notice("warning", "");
        refresh();
    } else if data["available"] == false {
        strip("기기 저장소를 사용할 수 없습니다. 온라인 조회만 가능합니다.");
    } else if force {
        visible("sync-strip", false);
    }
}
pub(super) fn poll(force: bool) {
    let Some(t) =
        VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.term_id))
    else {
        return;
    };
    if BUSY.get() || CHECKING.replace(true) {
        return;
    }
    let epoch = EPOCH.get();
    if force && offline() {
        label(
            "sync-message",
            "재연결 중　로그인 상태와 방 권한을 확인하고 있습니다…",
        );
    }
    spawn_local(async move {
        let result = api::call("connection", json!({"termId":t,"force":force})).await;
        if EPOCH.get() != epoch {
            return;
        }
        CHECKING.set(false);
        match result {
            Ok(v) => apply(v, force),
            Err(e) if e == "SESSION_EXPIRED" || e == "ACCESS_REVOKED" => expired(),
            _ => {}
        }
    });
}
fn refresh() {
    hub::load();
    alerts::reconnected();
    if dialog().open() || BUSY.get() {
        return;
    }
    let Some((page, follow)) = VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        let a = v.account.live()?;
        Some((v.page, a.open_record()))
    }) else {
        return;
    };
    match page {
        1 => reviews::reconnected(),
        2 if chat::active() => chat::refresh(),
        2 if files::active() => files::load(),
        3 => calendar::reconnected(),
        4 => budgets::reconnected(),
        7 => read_then(None, follow),
        _ => {}
    }
}
pub(super) fn handle(id: &str) -> bool {
    match id {
        "sync-hide" => visible("sync-strip", false),
        "sync-now" => poll(true),
        "sync-stay" => {
            CONFIRM.set(None);
            dialog().close();
        }
        "sync-leave" => {
            if let Some(next) = CONFIRM.take() {
                DRAFTS.set(0);
                dialog().close();
                action(&next);
            }
        }
        "reload" | "retry-read" | "refresh-account" if offline() => poll(true),
        _ if id.starts_with("term-") && offline() => {
            notice("warning", "임기 전환은 다시 연결된 뒤 가능합니다.")
        }
        _ if DRAFTS.get() > 0 && (matches!(id, "logout" | "close") || id.starts_with("term-")) => {
            CONFIRM.set(Some(id.into()));
            popup(
                "기기 초안을 지울까요?",
                format!(
                    r#"<p>서버에 저장하지 않은 기기 초안 {}건이 있습니다. 로그아웃, 임기 변경 또는 앱 종료 시 사라집니다.</p><div class="decision-buttons"><button id="sync-stay">돌아가기</button><button id="sync-leave">지우고 계속</button></div>"#,
                    DRAFTS.get()
                ),
            );
        }
        _ if offline()
            && (id.starts_with("hb-toggle-")
                || id.starts_with("hb-c-")
                || id.starts_with("ru-sign-")
                || id.starts_with("ru-withdraw-")
                || id.starts_with("ru-cancel-")
                || id.starts_with("ru-edit-")
                || id == "ru-log"
                || matches!(id, "ru-submit" | "ru-history" | "ru-import" | "ru-refresh")
                || id.starts_with("hb-work-")
                || id.starts_with("hb-confirm-")
                || matches!(
                    id,
                    "review-send"
                        | "review-check"
                        | "review-approve"
                        | "review-reject"
                        | "review-department-save"
                        | "review-comment"
                        | "review-revise"
                        | "review-correct"
                        | "expense-create"
                        | "hb-new"
                        | "hb-edit-exams"
                        | "hb-save-exams"
                        | "hb-save-weekly"
                        | "hb-save-schedule"
                        | "hb-add"
                        | "cl-new"
                        | "cl-save"
                        | "cl-day-add"
                        | "cl-edit"
                        | "cl-move"
                        | "cl-remove"
                        | "cl-ics"
                        | "hb-profile"
                        | "hb-personal"
                        | "hb-log"
                        | "hb-audit"
                        | "settings-open"
                        | "settings-account"
                )) =>
        {
            notice("warning", "서버에 연결한 뒤 사용할 수 있습니다.");
        }
        _ => return false,
    }
    true
}
pub(super) fn bind() {
    let tick = Closure::<dyn FnMut()>::new(|| poll(false));
    if window()
        .set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), 2000)
        .is_ok()
    {
        tick.forget();
    }
    for name in ["online", "offline"] {
        listen(&window(), name, |_| poll(true));
    }
}

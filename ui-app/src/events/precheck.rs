//! Tie each result to the checked form and the exact request that produced it.
use super::*;
use crate::precheck::{Card, Report};
use core_types::workspace::ReviewSubject;
use web_sys::HtmlSelectElement;

struct Session {
    key: (TermId, ReviewSubject),
    card: Card,
    request: u32,
    loading: bool,
}
thread_local! {
    static DOC:RefCell<Option<Session>>=const{RefCell::new(None)};
    static COST:RefCell<Option<Session>>=const{RefCell::new(None)};
    // Keep cancellation ids distinct from the general assistant's counter.
    static NEXT:Cell<u32>=const{Cell::new(0x8000_0000)};
}
fn next() -> u32 {
    NEXT.set(NEXT.get().wrapping_add(1) | 0x8000_0000);
    NEXT.get()
}
fn state<T>(expense: bool, f: impl FnOnce(&mut Option<Session>) -> T) -> T {
    if expense {
        COST.with_borrow_mut(f)
    } else {
        DOC.with_borrow_mut(f)
    }
}
fn slot(expense: bool) -> &'static str {
    if expense { "pc-cost" } else { "pc-doc" }
}
fn paint(expense: bool) {
    let Some(host) = document().get_element_by_id(slot(expense)) else {
        return;
    };
    state(expense, |s| match s {
        Some(s) if s.loading => {
            host.set_text_content(Some("사용 가능한 모델을 확인하고 있습니다."))
        }
        Some(s) => host.set_inner_html(&s.card.render(expense)),
        None if connection::offline() => {
            host.set_text_content(Some("다시 연결한 후에 검토할 수 있습니다."))
        }
        None if expense => {
            host.set_text_content(Some("필수 항목을 입력하면 의견을 요청할 수 있습니다."))
        }
        None => {}
    });
}
fn payload(term: TermId, request: Value) -> Value {
    json!({"roomId":null,"termId":term,"request":request})
}
fn stop(s: &mut Session) {
    if s.card.running {
        let args = payload(s.key.0, json!({"action":"cancel","id":s.request}));
        s.request = next();
        s.card.running = false;
        spawn_local(async move {
            let _ = api::call("ai_panel", args).await;
        });
    }
}
pub(super) fn edited(expense: bool) {
    state(expense, |s| {
        if let Some(s) = s {
            stop(s);
            s.card.result = None;
            if !s.card.providers.is_empty() {
                s.card.note.clear();
            }
        }
    });
}
pub(super) fn sync(expense: bool, key: Option<(TermId, ReviewSubject)>) {
    let start = state(expense, |s| {
        if s.as_ref().map(|s| &s.key) == key.as_ref() {
            return false;
        }
        if let Some(s) = s {
            stop(s);
        }
        *s = key.map(|key| Session {
            key,
            card: Card::default(),
            request: 0,
            loading: false,
        });
        s.is_some()
    });
    if start {
        run(expense, None);
    } else {
        paint(expense);
    }
}

fn run(expense: bool, provider: Option<String>) {
    let Some((term, id, args)) = state(expense, |s| {
        let s = s.as_mut()?;
        if s.loading || s.card.running || connection::offline() {
            return None;
        }
        let id = next();
        let request = if let Some(p) = provider {
            if !s.card.providers.iter().any(|(k, _)| k == &p) {
                return None;
            }
            s.card.choice = p;
            s.card.running = true;
            s.card.result = None;
            json!({"action":"precheck","id":id,"provider":s.card.choice,"subject":s.key.1})
        } else {
            s.loading = true;
            json!({"action":"usage"})
        };
        s.request = id;
        s.card.note.clear();
        Some((s.key.0, id, payload(s.key.0, request)))
    }) else {
        return;
    };
    paint(expense);
    spawn_local(async move {
        let response = api::call("ai_panel", args).await;
        if !state(expense, |s| s.as_ref().is_some_and(|s| s.request == id)) {
            return;
        }
        match response.as_ref().err().map(String::as_str) {
            Some("SESSION_EXPIRED") => return expired(),
            Some("ACCESS_REVOKED") => return reload(term, false),
            Some("STALE_REVIEW") if !expense => return reviews::stale_precheck(),
            _ => {}
        }
        state(expense, |s| {
            let Some(s) = s else {
                return;
            };
            s.card.running = false;
            match response {
                Ok(v) if s.loading => s.card.configure(&v),
                Ok(v) => {
                    let requested = s.card.choice.clone();
                    if v["usage"].is_object() {
                        s.card.configure(&v["usage"]);
                    }
                    match serde_json::from_value::<Report>(v) {
                        Ok(r) if r.provider == requested => s.card.result = Some(r),
                        _ => s.card.note = "검토 결과를 읽을 수 없습니다.".into(),
                    }
                }
                Err(e) => s.card.note = e,
            }
            s.loading = false;
        });
        paint(expense);
    });
}
pub(super) fn handle(id: &str) -> bool {
    let expense = id.starts_with("pc-cost-");
    let Some(op) = id
        .strip_prefix(slot(expense))
        .and_then(|s| s.strip_prefix('-'))
    else {
        return false;
    };
    match op {
        "stop" => {
            edited(expense);
            state(expense, |s| {
                if let Some(s) = s {
                    s.card.note = "검토를 중단했습니다.".into();
                }
            });
            paint(expense);
        }
        "refresh" => run(expense, None),
        "ask" => {
            let provider = by(&format!("{}-provider", slot(expense)))
                .unchecked_into::<HtmlSelectElement>()
                .value();
            run(expense, Some(provider));
        }
        _ => {}
    }
    true
}

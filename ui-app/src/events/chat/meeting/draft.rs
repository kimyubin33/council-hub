//! Suggestions remain outside the editable minutes until accepted by the host.
use super::*;
use web_sys::HtmlSelectElement;

thread_local! {
    static SERIAL:Cell<u32>=const{Cell::new(0x4000_0000)};
    static PENDING:Cell<Option<Scope>>=const{Cell::new(None)};
    static REPLY:RefCell<Value>=const{RefCell::new(Value::Null)};
}

fn payload(s: Scope, request: Value) -> Value {
    json!({"termId":s.term,"roomId":s.room,"request":request})
}
pub(super) fn reset() {
    let id = SERIAL.get();
    SERIAL.set(id.wrapping_add(1));
    REPLY.set(Value::Null);
    if let Some(s) = PENDING.take() {
        spawn_local(async move {
            let _ = api::call("ai_panel", payload(s, json!({"action":"cancel","id":id}))).await;
        });
    }
}

fn current(s: Scope, id: u32) -> bool {
    id == SERIAL.get() && s.valid() && dialog().open() && exists("mt-ai-body")
}
fn retry(msg: &str) {
    by("mt-ai-body").set_inner_html(&format!(
        r#"<p>{}</p><button id="mt-ai-refresh">모델 다시 확인</button>"#,
        plain(msg)
    ));
}
fn failed(s: Scope, e: &str) {
    match e {
        "SESSION_EXPIRED" => expired(),
        "ACCESS_REVOKED" => reload(s.term, false),
        _ => retry(e),
    }
}

pub(super) fn start(s: Scope) {
    reset();
    let id = SERIAL.get();
    if connection::offline() {
        retry("다시 연결한 뒤 요청하세요.");
        return;
    }
    label("mt-ai-body", "사용 가능한 모델 확인 중…");
    spawn_local(async move {
        let result = api::call("ai_panel", payload(s, json!({"action":"usage"}))).await;
        if !current(s, id) {
            return;
        }
        let usage = match result {
            Ok(v) => v,
            Err(e) => return failed(s, &e),
        };
        let mut card = crate::precheck::Card::default();
        card.configure(&usage);
        if card.providers.is_empty() {
            retry(if usage["enabled"] == true {
                "클라우드 한도에 도달했거나 사용 가능한 모델이 없습니다. 직접 작성할 수 있습니다."
            } else {
                "클라우드 AI가 꺼져 있습니다. 직접 작성할 수 있습니다."
            });
            return;
        }
        let mut options = String::new();
        for (k, m) in card.providers {
            options += &format!(
                r#"<option value="{}">{} · {}</option>"#,
                plain(&k),
                crate::assistant::name(&k),
                plain(&m)
            );
        }
        by("mt-ai-body").set_inner_html(&format!(r#"<div class="mt-ai-controls"><select id="mt-ai-provider" aria-label="회의록 초안 모델">{options}</select><button id="mt-ai-ask">초안 요청</button></div>"#));
    });
}
fn ask(s: Scope, m: &Value) {
    if !exists("mt-ai-provider") || connection::offline() || m["phase"] != "draft" {
        return;
    }
    let provider = by("mt-ai-provider")
        .unchecked_into::<HtmlSelectElement>()
        .value();
    reset();
    let id = SERIAL.get();
    PENDING.set(Some(s));
    let args = payload(
        s,
        json!({"action":"minutes","id":id,"provider":provider,"meeting_id":m["id"],"revision":m["revision"]}),
    );
    by("mt-ai-body").set_inner_html(r#"<p>안건별로 초안을 작성하고 있습니다. 아래에서 직접 작성해도 됩니다.</p><button id="mt-ai-stop">요청 중단</button>"#);
    spawn_local(async move {
        let result = api::call("ai_panel", args).await;
        if !current(s, id) {
            return;
        }
        PENDING.set(None);
        let m = selected();
        let reply = match result {
            Ok(v) => v,
            Err(e) => return failed(s, &e),
        };
        if reply["meeting_id"] != m["id"]
            || reply["revision"] != m["revision"]
            || rows(&reply["notes"]).len() != rows(&m["agenda"]).len()
        {
            retry("회의가 변경돼 초안을 표시하지 않았습니다.");
            return;
        }
        by("mt-ai-body").set_inner_html(&view::suggestion(&m, &reply));
        REPLY.set(reply);
    });
}

pub(super) fn handle(s: Scope, m: &Value, id: &str) {
    if !exists("mt-ai-body") || !dialog().open() {
        return;
    }
    match id {
        "mt-ai-ask" => ask(s, m),
        "mt-ai-refresh" => start(s),
        "mt-ai-stop" => {
            reset();
            retry("요청을 중단했습니다.");
        }
        _ => REPLY.with_borrow(|r| {
            if r["meeting_id"] != m["id"] || r["revision"] != m["revision"] {
                return;
            }
            if id == "mt-ai-fill" {
                let mut count = 0;
                for (i, n) in rows(&r["notes"]).iter().enumerate() {
                    for (prefix, key) in [("note", "discussion"), ("decision", "decision")] {
                        let input = area(&format!("mt-{prefix}-{i}"));
                        if input.value().trim().is_empty() && !raw(&n[key]).trim().is_empty() {
                            input.set_value(raw(&n[key]));
                            count += 1;
                        }
                    }
                }
                label(
                    "mt-ai-note",
                    &format!(
                        "빈칸 {count}개에 반영했습니다. 표결 결과와 직접 대조한 뒤 게시하세요."
                    ),
                );
            } else if let Some(i) = id
                .strip_prefix("mt-ai-task-")
                .and_then(|n| n.parse::<usize>().ok())
                && let Some(task) = rows(&r["tasks"]).get(i)
                && !by(id).has_attribute("disabled")
                && forms::insert_task(m, task)
            {
                attr(id, "disabled", "");
                label(id, "추가됨");
                label("mt-ai-note", "담당자·부담당자와 기한을 확인하세요.");
            }
        }),
    }
}

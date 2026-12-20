use super::{
    ledger::{call, current, finance},
    *,
};
use crate::{
    bank::import,
    opening::{Desk, Status},
};
use web_sys::HtmlSelectElement;

fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    finance(|l| l.opening.as_mut().map(f)).flatten()
}
fn draw() {
    change(true, |v| v.panel = false)
}
fn valid(g: u64, term: TermId) -> bool {
    REQUEST.get() == g && current() == Some(term) && desk(|_| ()).is_some()
}
fn error(s: &str) {
    desk(|d| {
        d.error = Some(s.into());
        d.busy = false;
    });
    draw()
}
fn failure(term: TermId, e: &str) {
    match e {
        "SESSION_EXPIRED" => expired(),
        "ACCESS_REVOKED" => reload(term, false),
        "DOCUMENT_CONFLICT" => {
            error("다른 담당자가 이미 요청했거나 장부가 열렸습니다. 새로고침하세요.")
        }
        "INVALID_DOCUMENT" => error("시작일과 기초 잔액, 거래별 잔액, 통장 확인액을 확인하세요."),
        _ => error("결과를 받지 못했습니다. 같은 내용으로 다시 시도하거나 새로고침하세요."),
    }
}
fn load(term: TermId) {
    let g = invalidate();
    finance(|l| {
        l.ledger = None;
        l.opening = Some(Desk {
            busy: true,
            ..Desk::default()
        });
    });
    draw();
    spawn_local(async move {
        let res = call(term, json!({"action":"openings"})).await;
        if !valid(g, term) {
            return;
        }
        let v = match res {
            Ok(v) => v,
            Err(e) => return failure(term, &e),
        };
        let Ok(status) = serde_json::from_value::<Status>(v) else {
            return error("개시 현황을 읽을 수 없습니다.");
        };
        desk(|d| {
            d.busy = false;
            d.date = status.today.clone();
            d.status = Some(status);
        });
        draw()
    })
}
fn capture(d: &mut Desk) {
    d.date = input("op-date").value();
    d.initial = input("op-initial").value();
    d.verified = input("op-verified").value();
    if let Some((_, c)) = &mut d.file {
        c.skip = input("op-first")
            .value()
            .parse::<usize>()
            .ok()
            .and_then(|s| s.checked_sub(1))
            .unwrap_or(101);
        for (i, n) in c.fields.iter_mut().enumerate() {
            *n = by(&format!("op-col-{i}"))
                .unchecked_into::<HtmlSelectElement>()
                .value()
                .parse()
                .unwrap_or(100);
        }
    }
}
fn choose(term: TermId) {
    let Some(file) = input("op-file").files().and_then(|f| f.get(0)) else {
        return;
    };
    desk(|d| {
        capture(d);
        d.file = None;
        d.error = None;
        d.busy = true;
    });
    if file.size() > import::LIMIT as f64 {
        return error("5MB 이하 파일을 선택하세요.");
    }
    let g = invalidate();
    draw();
    spawn_local(async move {
        let data = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        if !valid(g, term) {
            return;
        }
        let Ok(raw) = data else {
            return error("파일을 읽지 못했습니다.");
        };
        let grid = match import::read(&file.name(), &js_sys::Uint8Array::new(&raw).to_vec()) {
            Ok(v) => v,
            Err(e) => return error(e),
        };
        let c = import::guess(&grid);
        desk(|d| {
            d.busy = false;
            if let Some(first) = import::movements(&grid, &c)
                .ok()
                .and_then(|v| v.into_iter().map(|r| r.date).min())
            {
                d.date = first;
            }
            d.file = Some((grid, c));
        });
        draw();
    })
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(doc, "change", |e| {
        if let Some(el) = target(&e)
            && el.id() == "op-file"
            && let Some(term) = current()
        {
            choose(term)
        }
    })
}
fn send(term: TermId) {
    dialog().close();
    let Some(key) = reviews::request_key() else {
        return error("요청 번호를 생성하지 못했습니다.");
    };
    let Some(job) = desk(|d| {
        let body = json!(d.ready.as_ref()?);
        let job = d
            .retry
            .as_ref()
            .filter(|r| r["body"] == body)
            .cloned()
            .unwrap_or_else(|| json!({"action":"open_ledger","body":body,"key":key}));
        d.retry = Some(job.clone());
        d.busy = true;
        d.error = None;
        Some(job)
    })
    .flatten() else {
        return;
    };
    let g = invalidate();
    draw();
    spawn_local(async move {
        let res = call(term, job).await;
        if !valid(g, term) {
            return;
        }
        match res {
            Ok(_) => load(term),
            Err(e) => failure(term, &e),
        }
    })
}
pub(super) fn handle(id: &str) -> bool {
    let Some(op) = id.strip_prefix("op-") else {
        return false;
    };
    let Some(term) = current() else { return false };
    if desk(|d| d.busy) == Some(true) {
        return true;
    }
    match op {
        "open" | "refresh" => load(term),
        "back" => {
            finance(|l| l.opening = None);
            ledger::handle("lg-open");
        }
        "pick" => input("op-file").click(),
        "clear" => {
            desk(|d| {
                capture(d);
                d.file = None;
                d.error = None;
            });
            draw()
        }
        "preview" => {
            desk(|d| {
                capture(d);
                d.error = None;
                match d.preview() {
                    Ok(p) => d.ready = Some(p),
                    Err(e) => d.error = Some(e),
                }
            });
            draw()
        }
        "edit" => {
            desk(|d| {
                d.ready = None;
                d.error = None;
            });
            draw()
        }
        "review" => {
            if let Some(id) = desk(|d| Some(d.status.as_ref()?.request.as_ref()?.id)).flatten() {
                reviews::open_notification(id)
            }
        }
        "send" => {
            if let Some((count, amount)) = desk(|d| {
                d.ready
                    .as_ref()
                    .map(|p| (p.rows.len(), crate::opening::won(&p.verified)))
            })
            .flatten()
            {
                popup(
                    "장부 개시 요청",
                    format!(
                        r#"<div class="expense"><p>이전 거래 {count}건을 반영한 통장 잔액은 {amount}입니다. 두 결재자가 승인하면 장부가 열립니다.</p>
                <p>거래와 적요는 공식 기록으로 남습니다. 민감한 정보가 없는지 확인하세요.</p>
                <footer><button class="primary" id="op-confirm">확인 후 요청</button></footer></div>"#
                    ),
                )
            }
        }
        "confirm" => send(term),
        _ => {}
    }
    true
}

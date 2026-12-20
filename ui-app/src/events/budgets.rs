use super::*;
use crate::budgets::{Desk, Entry, Snapshot};
use web_sys::HtmlSelectElement;

fn desk<T>(f: impl FnOnce(&mut Desk, TermId) -> T) -> Option<T> {
    VIEW.with_borrow_mut(|s| {
        let v = s.as_mut()?;
        let Account::Server(live) = &mut v.account else {
            return None;
        };
        (v.page == 4).then(|| f(&mut live.budgets, live.space.profile.member.term_id))
    })
}
pub(super) fn active() -> bool {
    desk(|_, _| ()).is_some()
}
pub(super) fn bind() {
    listen(&dialog(), "cancel", |e| {
        if desk(|d, _| d.sending) == Some(true) {
            e.prevent_default();
        }
    });
}
fn auth_error(term: TermId, result: &Result<Value, String>) -> bool {
    match result.as_ref().err().map(String::as_str) {
        Some("SESSION_EXPIRED") => expired(),
        Some("ACCESS_REVOKED") => reload(term, false),
        _ => return false,
    }
    true
}
pub(super) fn reconnected() {
    if ledger::finance(|l| {
        l.budgets.form.is_none()
            && !l.budgets.sending
            && l.ledger.is_none()
            && l.bank.is_none()
            && l.opening.is_none()
            && l.closing.is_none()
    }) == Some(true)
    {
        load(false);
    }
}
pub(super) fn load(submitted: bool) {
    let Some(term) = desk(|d, t| {
        *d = Desk {
            semester: d.semester,
            submitted,
            ..Desk::default()
        };
        t
    }) else {
        return;
    };
    let generation = invalidate();
    change(true, |v| v.panel = false);
    spawn_local(async move {
        let result = api::call(
            "documents",
            json!({"termId":term,"request":{"action":"budgets"}}),
        )
        .await;
        if REQUEST.get() != generation || auth_error(term, &result) {
            return;
        }
        let data = result
            .ok()
            .and_then(|v| serde_json::from_value::<Snapshot>(v).ok());
        desk(|d, _| {
            if d.semester == 0 {
                d.semester = data.as_ref().map_or(1, |s| s.semester);
            }
            d.data = data;
            d.error = d.period().is_none();
        });
        change(true, |_| {});
    });
}

fn detail(index: usize) {
    let Some((term, id, previous)) = desk(|d, t| {
        let id = d.period()?.lines.get(index)?.id;
        d.error = false;
        d.entries = None;
        Some((t, id, d.selected.replace(index)))
    })
    .flatten() else {
        return;
    };
    if let Some(old) = previous {
        attr(&format!("budget-line-{old}"), "aria-pressed", "false");
    }
    attr(&format!("budget-line-{index}"), "aria-pressed", "true");
    change(false, |v| v.panel = true);
    let generation = invalidate();
    spawn_local(async move {
        let result = api::call(
            "documents",
            json!({"termId":term,"request":{"action":"budget_line","line_id":id}}),
        )
        .await;
        if REQUEST.get() != generation || auth_error(term, &result) {
            return;
        }
        let entries = result
            .ok()
            .filter(|v| v["id"] == json!(id))
            .and_then(|mut v| {
                let mut holds = serde_json::from_value::<Vec<Entry>>(v["holds"].take()).ok()?;
                holds.extend(serde_json::from_value::<Vec<Entry>>(v["entries"].take()).ok()?);
                Some(holds)
            });
        desk(|d, _| {
            d.error = entries.is_none();
            d.entries = entries;
        });
        change(false, |_| {});
    });
}

fn show_form() {
    if let Some(html) = desk(|d, _| d.edit()).flatten() {
        popup("예산안 작성", html);
    }
}

fn capture(d: &mut Desk) {
    if let Some(form) = &mut d.form {
        for (i, amount) in form.amounts.iter_mut().enumerate() {
            *amount = input(&format!("budget-old-{i}")).value();
        }
        for (i, row) in form.rows.iter_mut().enumerate() {
            row.department = by(&format!("budget-dept-{i}"))
                .unchecked_into::<HtmlSelectElement>()
                .value();
            row.name = input(&format!("budget-name-{i}")).value();
            row.amount = input(&format!("budget-new-{i}")).value();
        }
        form.reason = input("budget-reason").value();
    }
}

fn preview() {
    let Some(result) = desk(|d, _| {
        capture(d);
        d.preview()
    }) else {
        return;
    };
    match result {
        Ok((body, html)) => {
            let Some(key) = reviews::request_key() else {
                notice("budget-error", "요청 번호를 만들 수 없습니다.");
                return;
            };
            desk(|d, _| {
                if let Some(f) = &mut d.form {
                    f.request = Some(json!({"action":"propose_budget","body":body,"key":key}));
                }
            });
            popup("예산안 최종 확인", html);
            by("modal").set_scroll_top(0);
        }
        Err(e) => notice("budget-error", &e),
    }
}

fn send(term: TermId) {
    let Some(request) = desk(|d, _| {
        let request = d.form.as_ref()?.request.clone()?;
        d.sending = true;
        Some(request)
    })
    .flatten() else {
        return;
    };
    let generation = invalidate();
    notice("budget-error", "");
    label("budget-send", "제출 중…");
    spawn_local(async move {
        let result = api::call("documents", json!({"termId":term,"request":request})).await;
        if REQUEST.get() != generation || auth_error(term, &result) {
            return;
        }
        desk(|d, _| d.sending = false);
        match result {
            Ok(_) => {
                dialog().close();
                load(true);
            }
            Err(e) if e == "DOCUMENT_CONFLICT" => {
                popup("예산 확인 필요",r#"<p role="alert">검토 중인 안이 있거나 배정액·집행액이 바뀌었습니다. 최신 예산을 확인한 뒤 다시 작성하세요.</p><button id="budget-refresh">예산 새로고침</button>"#.into());
            }
            Err(e) => {
                label("budget-send", "다시 시도");
                notice(
                    "budget-error",
                    if e == "INVALID_DOCUMENT" {
                        "항목과 사유를 다시 확인하세요."
                    } else {
                        "제출 여부를 확인할 수 없습니다. 같은 요청으로 다시 시도하세요."
                    },
                );
            }
        }
    });
}

pub(super) fn handle(id: &str) -> bool {
    let Some((term, busy)) = desk(|d, t| (t, d.sending)) else {
        return false;
    };
    if busy {
        return !matches!(id, "minimize" | "maximize" | "close");
    }
    let index = |prefix: &str| id.strip_prefix(prefix)?.parse::<usize>().ok();
    match id {
        "budget-refresh" => {
            dialog().close();
            load(false);
        }
        "budget-term-1" | "budget-term-2" => {
            invalidate();
            desk(|d, _| {
                d.semester = if id == "budget-term-1" { 1 } else { 2 };
                d.selected = None;
                d.entries = None;
                d.form = None;
                d.error = false;
                d.submitted = false;
            });
            change(true, |v| v.panel = false);
        }
        "budget-retry" => {
            if let Some(i) = desk(|d, _| d.selected).flatten() {
                detail(i);
            }
        }
        "budget-open" => {
            desk(|d, _| d.start());
            show_form();
            by("modal").set_scroll_top(0);
        }
        "budget-back" => show_form(),
        "budget-cancel" => {
            dialog().close();
            desk(|d, _| d.form = None);
        }
        "budget-preview" => preview(),
        "budget-send" => send(term),
        _ if id == "budget-add" || index("budget-remove-").is_some() => {
            let next = desk(|d, _| {
                capture(d);
                let f = d.form.as_mut()?;
                if let Some(i) = index("budget-remove-") {
                    if i < f.rows.len() {
                        f.rows.remove(i);
                    }
                    return None;
                }
                if f.rows.len() >= 100 {
                    return None;
                }
                f.rows.push(Default::default());
                Some(f.rows.len() - 1)
            })
            .flatten();
            show_form();
            if let Some(i) = next {
                focus(&format!("budget-name-{i}"));
            } else if id == "budget-add" {
                notice("budget-error", "한 번에 최대 100개까지 추가할 수 있습니다.");
            }
        }
        _ => {
            if let Some(i) = index("budget-line-") {
                detail(i);
            } else {
                return false;
            }
        }
    }
    true
}

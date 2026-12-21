//! Desktop document actions. All reads and writes go through one scoped IPC command.
use super::*;
mod local;
use crate::reviews::{Desk, Editor, File, KINDS, department_options};
use core_approval::Draft;
use core_types::{DocumentId, DocumentStatus, workspace::Workspace};
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlSelectElement, HtmlTextAreaElement};
const INVALID: &str = "서류 응답을 확인할 수 없습니다. 다시 열어 주세요.";

fn desk<T>(f: impl FnOnce(&mut Desk, &Workspace) -> T) -> Option<T> {
    VIEW.with_borrow_mut(|s| {
        let v = s.as_mut()?;
        let Account::Server(live) = &mut v.account else {
            return None;
        };
        (v.page == 1).then(|| f(&mut live.reviews, &live.space))
    })
}
pub fn active() -> bool {
    desk(|_, _| ()).is_some()
}
fn select(id: &str) -> String {
    by(id).unchecked_into::<HtmlSelectElement>().value()
}
fn area(id: &str) -> String {
    by(id).unchecked_into::<HtmlTextAreaElement>().value()
}
fn now() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}
fn refresh(panel: Option<bool>) {
    change(true, |v| {
        if let Some(b) = panel {
            v.panel = b;
        }
    });
}

fn freeze_inputs(frozen: bool) {
    for id in [
        "review-note",
        "review-title",
        "review-department",
        "review-body",
        "review-as",
    ] {
        if let Some(element) = document().get_element_by_id(id) {
            let _ = element.toggle_attribute_with_force("disabled", frozen);
        }
    }
}

// While typing, replace only the checks. Replacing the form would move the
// caret and interrupt Korean IME composition during a background save.
pub(super) fn editor_status(d: &Desk) {
    let Some(e) = &d.editor else {
        return;
    };
    let pending = e.local.is_some() && d.retry.is_some() && !d.busy && !e.dirty();
    let text = if pending {
        "기기 저장됨 · 서버 저장 여부 미확인".into()
    } else {
        e.save_label(d.busy)
    };
    label("review-saved", &text);
    label(
        "review-save",
        if connection::offline() {
            "기기에 저장"
        } else if e.local.is_some() {
            "서버에 초안 저장"
        } else {
            "초안 저장"
        },
    );
    label(
        "review-length",
        &format!("{} / 20,000자", e.draft.body.chars().count()),
    );
    let _ = by("review-save").toggle_attribute_with_force("disabled", d.busy);
}
pub(super) fn disconnected() {
    if desk(|d, _| d.editor.is_some()) == Some(true) {
        stale("다시 연결되면 규칙 검사를 다시 실행해 주세요.");
    }
}
fn stale(reason: &str) {
    desk(|d, _| {
        if let Some(e) = &mut d.editor {
            e.checked = false;
            d.message = reason.into();
        }
    });
    status();
}
pub(super) fn stale_precheck() {
    stale("저장본이 변경되었습니다. 서류를 다시 열어 점검해 주세요.");
}
pub(super) fn open_checks() {
    let Some((ready, can_check)) = desk(|d, _| {
        let e = d.editor.as_ref()?;
        Some((
            e.ready(),
            e.complete() && !d.busy && d.retry.is_none() && e.local.is_none(),
        ))
    })
    .flatten() else {
        label("ai-status", "작성 중인 서류를 먼저 여세요.");
        return;
    };
    assistant::close();
    change(false, |v| v.panel = true);
    if !ready && can_check && !connection::offline() {
        save(true);
    }
}
fn status() {
    desk(|d, _| {
        label("review-error-text", &d.error);
        visible("review-error", !d.error.is_empty());
        visible("review-retry", d.retry.is_some());
        notice("review-notice", &d.message);
        let _ = by("content").set_attribute("aria-busy", if d.busy { "true" } else { "false" });
    });
    change(false, |_| {});
}

pub fn leaving(next: &str) -> bool {
    let Some((busy, dirty)) = desk(|d, _| {
        (
            d.busy,
            d.editor.as_ref().is_some_and(Editor::dirty)
                || !d.note.trim().is_empty()
                || (d.retry.as_ref().is_some_and(|r| r["key"].is_string())
                    && (d.editor.as_ref().is_none_or(|e| e.local.is_none())
                        || !d.error.is_empty())),
        )
    }) else {
        return false;
    };
    if busy {
        return true;
    }
    if !dirty {
        return false;
    }
    popup(
        "변경 사항을 남기지 않고 이동할까요?",
        format!(
            r#"<p>아직 저장을 확인하지 못한 내용이나 등록 전 의견이 있습니다. 계속하면 현재 입력을 잃을 수 있습니다.</p>
        <div class="decision-buttons"><button id="review-cancel">돌아가기</button><button id="review-discard-{next}">계속 이동</button></div>"#
        ),
    );
    true
}

pub fn bind(doc: &web_sys::Document) {
    listen(doc, "input", |ev| {
        let Some(id) = target(&ev).map(|el| el.id()) else {
            return;
        };
        if id == "review-note" {
            desk(|d, _| d.note = area("review-note"));
            return;
        }
        if !matches!(
            id.as_str(),
            "review-title" | "review-body" | "review-department"
        ) {
            return;
        }
        desk(|d, _| {
            if let Some(e) = &mut d.editor {
                e.draft.title = input("review-title").value();
                e.draft.body = area("review-body");
                e.draft.department_id = select("review-department").parse().ok();
                e.checked = false;
                d.message.clear();
            }
        });
        status();
    });
    let timer = Closure::<dyn FnMut()>::new(|| {
        if !dialog().open()
            && desk(|d, _| {
                !d.busy && d.error.is_empty() && d.editor.as_ref().is_some_and(Editor::dirty)
            }) == Some(true)
        {
            if connection::offline()
                || desk(|d, _| d.editor.as_ref().is_some_and(|e| e.local.is_some())) == Some(true)
            {
                local::save();
            } else {
                save(false);
            }
        }
    });
    if window()
        .set_interval_with_callback_and_timeout_and_arguments_0(
            timer.as_ref().unchecked_ref(),
            5000,
        )
        .is_ok()
    {
        timer.forget();
    }
}

pub(super) fn reconnected() {
    if let Some((editing, detail)) = desk(|d, _| {
        (
            d.editor.is_some() || d.busy || !d.note.is_empty() || d.retry.is_some(),
            d.file.as_ref().map(|f| f.item.id),
        )
    }) {
        if editing {
            status();
        } else if let Some(doc) = detail {
            dispatch(self::detail(doc));
        } else {
            load_list();
        }
    }
}
pub fn load_list() {
    dispatch(json!({"action":"list"}));
}
pub(super) fn open_notification(id: DocumentId) {
    change(true, |v| v.navigate(1));
    dispatch(detail(id));
}
fn detail(id: DocumentId) -> Value {
    json!({"action":"detail","id":id})
}
pub(super) fn request_key() -> Option<String> {
    let mut bytes = [0; 16];
    if window()
        .crypto()
        .and_then(|c| c.get_random_values_with_u8_array(&mut bytes))
        .is_err()
    {
        notice("warning", "저장 요청 번호를 생성할 수 없습니다.");
        return None;
    }
    Some(format!("{:032x}", u128::from_be_bytes(bytes)))
}
fn write(op: &str, id: Option<DocumentId>, body: Value, check: bool) {
    let Some(key) = request_key() else {
        return;
    };
    dispatch(json!({"action":op,"id":id,"body":body,"key":key,"check_after":check}));
}

fn save(check: bool) {
    if connection::offline() {
        local::save();
        return;
    }
    let Some((id, revision, kind, draft, dirty)) = desk(|d, _| {
        let e = d.editor.as_ref()?;
        Some((
            e.id,
            e.revision,
            e.kind.clone(),
            e.draft.clone(),
            e.dirty() || e.local.is_some(),
        ))
    })
    .flatten() else {
        return;
    };
    if let Some(req) = desk(|d, _| d.retry.clone()).flatten()
        && matches!(req["action"].as_str(), Some("create" | "edit"))
    {
        dispatch(req);
        return;
    }
    if id.is_none() {
        write("create", None, json!({"kind":kind,"draft":draft}), check);
    } else if dirty {
        write(
            "edit",
            id,
            json!({"revision":revision,"title":draft.title,"body":draft.body,"department_id":draft.department_id}),
            check,
        );
    } else if check {
        dispatch(json!({"action":"precheck","id":id}));
    } else {
        status();
    }
}

fn dispatch(job: Value) {
    let Some((term, previous)) = desk(|d, w| {
        if d.busy {
            return None;
        }
        d.busy = true;
        if job["action"] == "precheck"
            && let Some(e) = &mut d.editor
        {
            e.checked = false;
        }
        d.error.clear();
        let previous = d.retry.take();
        if job["action"] != "detail" {
            d.message.clear();
        }
        Some((w.profile.member.term_id, previous))
    })
    .flatten() else {
        return;
    };
    let id = invalidate();
    status();
    // Users may continue editing an autosave snapshot. Do not accept more text
    // while a submission or review is about to replace the open form.
    if !matches!(job["action"].as_str(), Some("edit" | "create" | "precheck")) {
        freeze_inputs(true);
    }
    let mut request = job.clone();
    if let Some(fields) = request.as_object_mut() {
        fields.remove("check_after");
    }
    spawn_local(async move {
        let response = api::call("documents", json!({"termId":term,"request":request})).await;
        if REQUEST.get() != id {
            return;
        }
        desk(|d, _| d.busy = false);
        freeze_inputs(false);
        let result = match response {
            Err(e) if e == "DRAFT_UNCERTAIN" => {
                // An in-flight request may already have committed. Retain the
                // original idempotency key, but never retry without a click.
                desk(|d, _| d.retry = Some(request));
                connection::poll(true);
                local::save();
                return;
            }
            Err(e) if e == "SESSION_EXPIRED" => {
                expired();
                return;
            }
            Err(e) if e == "ACCESS_REVOKED" => {
                reload(term, false);
                return;
            }
            Err(e)
                if e == "OFFLINE_ONLY"
                    && matches!(job["action"].as_str(), Some("create" | "edit")) =>
            {
                desk(|d, _| d.retry = previous);
                local::save();
                return;
            }
            Err(e) => Err(e),
            Ok(data) => apply(&job, data),
        };
        match result {
            Ok(Some(next)) => dispatch(next),
            Ok(None) => {}
            Err(e) => {
                desk(|d, _| {
                    d.message.clear();
                    if e == "OFFLINE_MISS" {
                        d.error =
                            "이 기기에 저장되지 않은 서류입니다. 연결 후 다시 열어 주세요.".into();
                    } else if e == "OFFLINE_ONLY" {
                        d.error = "서버에 연결한 뒤 사용할 수 있습니다.".into();
                    } else if e == "DEVICE_CANCELLED" || e == "DEVICE_UNAVAILABLE" {
                        d.retry = None;
                        d.error = if e == "DEVICE_CANCELLED" {
                            "본인 확인이 취소되어 승인 요청을 보내지 않았습니다."
                        } else {
                            "기기에서 본인을 확인할 수 없습니다. 화면 잠금을 설정하고 다시 시도하세요."
                        }.into();
                    } else if e == "BUDGET_EXCEEDED" {
                        d.error="다른 결의나 예산 변경으로 잔액이 부족해 승인하지 못했습니다. 새로고침 후 예산을 확인하세요.".into();
                    } else if e == "INVALID_DOCUMENT" {
                        d.error = "서류 입력값과 담당 부서를 확인해 주세요.".into();
                    } else if e == "DOCUMENT_CONFLICT" {
                        d.error=if job["action"]=="approve" && d.file.as_ref().is_some_and(|f|f.item.kind=="closing"){
                            "마감 조건이나 결재 상태가 바뀌었습니다. 점검표를 다시 확인하고, 장부·대조 결과가 변경됐다면 사유를 적어 반려한 뒤 새 마감을 요청하세요."
                        } else if job["action"]=="approve" && d.file.as_ref().is_some_and(|f|f.item.kind=="budget"){
                            "예산안을 승인하지 못했습니다. 최신 결재 상태와 권한, 집행액과 결의 중 금액을 확인하세요. 감액이 불가능하면 사유를 적어 반려하세요."
                        } else {
                            "서류가 이미 변경되었거나 결재 권한이 만료됐습니다. 최신 내용을 다시 열어 주세요."
                        }.into();
                        if let Some(editor) = &mut d.editor {
                            editor.checked = false;
                        }
                    } else {
                        d.error = e;
                        d.retry = Some(job);
                    }
                });
                status();
                by("content").set_scroll_top(0);
            }
        }
    });
}

fn apply(job: &Value, data: Value) -> Result<Option<Value>, String> {
    let op = job["action"].as_str().ok_or(INVALID)?;
    let document_id =
        |v: &Value| serde_json::from_value::<DocumentId>(v.clone()).map_err(|_| INVALID.to_owned());
    match op {
        "list" => {
            let rows = serde_json::from_value(data["documents"].clone()).map_err(|_| INVALID)?;
            desk(|d, _| {
                d.rows = rows;
                d.file = None;
                d.editor = None;
                d.note.clear();
            });
            refresh(Some(false));
        }
        "detail" => {
            let file: File = serde_json::from_value(data).map_err(|_| INVALID)?;
            if file.item.id != document_id(&job["id"])? {
                return Err(INVALID.into());
            }
            desk(|d, w| d.open(file, w.profile.member.user_id)).ok_or(INVALID)??;
            refresh(Some(!cfg!(feature = "mobile")));
        }
        "create" | "edit" => {
            let id = document_id(&data["id"])?;
            let rev = data["revision"].as_i64().ok_or(INVALID)?;
            let mut sent = job["body"].clone();
            if op == "create" {
                sent = sent["draft"].clone();
            } else if let Some(o) = sent.as_object_mut() {
                o.remove("revision");
            }
            let draft: Draft = serde_json::from_value(sent).map_err(|_| INVALID)?;
            if desk(|d, _| {
                d.editor
                    .as_ref()
                    .is_some_and(|e| e.local.is_some() && e.draft != draft)
            }) == Some(true)
            {
                desk(|d, _| {
                    if let Some(e) = &mut d.editor {
                        e.saved(id, rev, draft, now());
                    }
                });
                local::save();
                return Ok(None);
            }
            if let Some(key) = desk(|d, _| d.editor.as_mut()?.local.take()).flatten() {
                local::delete_after_save(key);
            }
            let same = desk(|d, _| {
                let e = d.editor.as_mut()?;
                e.saved(id, rev, draft, now());
                if !e.dirty() && job["check_after"] == true {
                    Some(())
                } else {
                    None
                }
            })
            .flatten()
            .is_some();
            if same {
                return Ok(Some(json!({"action":"precheck","id":id})));
            }
            status();
        }
        "precheck" => {
            desk(|d, _| {
                if let Some(e) = d.editor.as_mut() {
                    e.checked = data["ready"] == true
                        && data["revision"] == e.revision
                        && !e.dirty()
                        && job["id"] == json!(e.id)
                        && data["missing"].as_array().is_some_and(Vec::is_empty);
                    if e.ready() {
                        d.message =
                            "규칙 검사를 통과했습니다. AI 의견 없이도 제출할 수 있습니다.".into();
                    } else {
                        d.error = "저장된 초안과 입력 내용을 확인한 뒤 다시 점검해 주세요.".into();
                    }
                }
            });
            status();
        }
        _ => {
            let id = document_id(&job["id"])?;
            desk(|d, _| {
                d.message = match op {
                    "submit" => "제출했습니다. 두 사람의 검토를 기다립니다.",
                    "approve" if data["status"] == "Approved" => {
                        "두 사람이 모두 승인해 통과했습니다."
                    }
                    "approve" => "승인했습니다. 다른 결재자의 검토를 기다립니다.",
                    "reject" => "반려했습니다. 이번 검토가 종료됐습니다.",
                    "department" => "담당 부서를 교정했습니다. 새 회차에서 다시 검토합니다.",
                    "comment" => "의견을 등록했습니다.",
                    "revise" => "반려된 서류를 새 초안으로 열었습니다.",
                    _ => return,
                }
                .into();
                d.file = None;
                d.editor = None;
                d.note.clear();
                d.rows.clear();
            });
            refresh(Some(false));
            return Ok(Some(detail(id)));
        }
    }
    let _ = by("content").set_attribute("aria-busy", "false");
    Ok(None)
}

fn confirm(title: &str, description: &str, extra: String, op: &str, label: &str) {
    let description = crate::view::plain(description);
    popup(
        title,
        format!(
            r#"<div class="review-dialog"><p>{description}</p>{extra}
        <p id="review-problem" role="alert" hidden></p>
        <div class="decision-buttons"><button id="review-cancel">취소</button>
        <button id="review-confirm-{op}" class="primary">{label}</button></div></div>"#
        ),
    );
}
fn prompt(op: &str) {
    desk(|d, w| {
        if op == "send" {
            if let Some(e) = &d.editor
                && e.ready()
            {
                let who = match w.profile.member.role {
                    core_types::Role::President => "부학회장과 담당 부장 한 명",
                    core_types::Role::VicePresident => "학회장과 담당 부장 한 명",
                    _ => "학회장과 부학회장",
                };
                confirm(
                    "서류를 제출할까요?",
                    &format!("제출하면 내용을 고칠 수 없습니다. {who}에게 검토를 요청합니다."),
                    String::new(),
                    op,
                    "제출",
                );
            }
            return;
        }
        let Some(f) = &d.file else {
            return;
        };
        if !d.note.trim().is_empty() {
            notice(
                "warning",
                "작성 중인 의견을 등록하거나 비운 뒤 진행해 주세요.",
            );
            return;
        }
        let delegated = f.item.delegation_id.is_some()
            && (f.item.pending_as.is_none() || select("review-as") == "delegate");
        let as_role = if delegated {
            format!(
                "{} 대행으로 ",
                f.item.delegate_for.map_or("결재자", |r| r.label())
            )
        } else {
            String::new()
        };
        match op {
            "approve" if f.expense.is_some() => {
                if let Some(x) = &f.expense {
                    confirm(
                        "지출 결의서를 승인할까요?",
                        &format!(
                            "{as_role}승인 후에는 취소할 수 없습니다. 공동 결재가 끝나면 ‘{}’ 항목에서 {}이 예약됩니다.",
                            x.name,
                            x.amount()
                        ),
                        String::new(),
                        op,
                        "승인",
                    );
                }
            }
            "approve" if f.item.kind == "budget" => confirm(
                "이 예산안을 승인할까요?",
                &format!(
                    "{as_role}승인한 뒤에는 결정을 바꿀 수 없습니다. 두 결재가 모두 끝나면 해당 학기 배정액이 즉시 바뀝니다."
                ),
                String::new(),
                op,
                "승인",
            ),
            "approve" if f.item.kind == "opening" => confirm(
                "통장 잔액을 확인했나요?",
                &format!(
                    "{as_role}기초 잔액과 이전 거래를 반영한 잔액이 통장과 일치하는지 확인하세요. 공동 승인 즉시 장부가 열리고 다시 가져올 수 없습니다."
                ),
                String::new(),
                op,
                "잔액 확인 후 승인",
            ),
            "approve" if f.item.kind == "closing" => confirm(
                "이 달의 마감을 승인할까요?",
                &format!(
                    "{as_role}승인은 취소할 수 없습니다. 공동 승인이 끝나면 장부와 통장 대조가 잠기고 보존용 묶음이 생성됩니다."
                ),
                String::new(),
                op,
                "마감 승인",
            ),
            "approve" if f.item.kind == "settings" => confirm(
                "이 설정 변경을 승인할까요?",
                "학회장과 부학회장이 모두 승인하면 학생회 전체 계정에 즉시 적용됩니다. 승인 후에는 취소할 수 없습니다.",
                String::new(),
                op,
                "승인",
            ),
            "approve" => confirm(
                "이 서류를 승인할까요?",
                &format!("{as_role}승인하면 취소하거나 반려로 바꿀 수 없습니다."),
                String::new(),
                op,
                "승인",
            ),
            "reject" => {
                confirm("반려 사유",&format!("{as_role}반려하면 이 회차의 검토가 종료됩니다."),
                    r#"<textarea rows="5" id="review-reason" maxlength="4000" aria-label="반려 사유" placeholder="수정할 내용을 10자 이상 작성하세요."></textarea>"#.into(),op,"반려");
                focus("review-reason");
            }
            "correct" if f.can_correct(w.profile.member.user_id) => {
                let options = department_options(w, f.item.department_id, true);
                confirm(
                    "담당 부서 교정",
                    "기존 결정은 이전 회차에 남고 두 자리 모두 다시 승인받아야 합니다.",
                    format!(
                        r#"<label>새 담당 부서<select id="review-correction">{options}</select></label>"#
                    ),
                    op,
                    "교정",
                );
            }
            "revise" => confirm(
                "수정본을 작성할까요?",
                "기존 서류와 반려 사유는 그대로 남습니다. 수정본을 제출하면 두 사람이 다시 검토합니다.",
                String::new(),
                op,
                "수정본 작성",
            ),
            _ => {}
        }
    });
}

fn commit(op: &str) {
    let command = desk(|d, w| {
        if op == "send" {
            let e = d.editor.as_ref().filter(|e| e.ready())?;
            return Some(("submit", e.id?, json!({"revision":e.revision})));
        }
        let f = d.file.as_ref()?;
        let item = &f.item;
        let target = item.target?;
        let mut body = json!({"target":target});
        let name = match op {
            "approve" | "reject" if item.pending(w.profile.member.user_id) => {
                if let Some(id) = item.delegation_id
                    && (item.pending_as.is_none() || select("review-as") == "delegate")
                {
                    body["delegation_id"] = json!(id);
                }
                if op == "reject" {
                    let text = area("review-reason")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if text.chars().count() < 10 {
                        notice("review-problem", "공백을 정리한 뒤 10자 이상이어야 합니다.");
                        focus("review-reason");
                        return None;
                    }
                    body["reason"] = json!(text);
                    "reject"
                } else {
                    "approve"
                }
            }
            "correct" if f.can_correct(w.profile.member.user_id) => {
                body["department_id"] = json!(select("review-correction"));
                "department"
            }
            "comment" => {
                if d.note.trim().is_empty() {
                    focus("review-note");
                    return None;
                }
                body["body"] = json!(d.note.trim());
                "comment"
            }
            "revise"
                if item.author == w.profile.member.user_id
                    && item.status == DocumentStatus::Rejected =>
            {
                body = json!(target);
                "revise"
            }
            _ => return None,
        };
        Some((name, item.id, body))
    })
    .flatten();
    if let Some((action, id, body)) = command {
        dialog().close();
        write(action, Some(id), body, false);
    }
}

pub fn handle(id: &str) -> bool {
    if !active() {
        return false;
    }
    if matches!(id, "minimize" | "maximize" | "dismiss" | "warning") {
        return false;
    }
    if desk(|d, _| d.busy) == Some(true) {
        return true;
    }
    if let Some(next) = id.strip_prefix("review-discard-") {
        dialog().close();
        desk(|d, _| {
            d.note.clear();
            d.retry = None;
            if let Some(e) = &mut d.editor {
                e.draft = e.saved.clone();
            }
        });
        action(next);
        return true;
    }
    if (matches!(
        id,
        "logout" | "close" | "refresh-account" | "review-back" | "review-reload" | "review-refresh"
    ) || id.starts_with("term-"))
        && leaving(id)
    {
        return true;
    }
    if !id.starts_with("review-") {
        return false;
    }
    // When delivery is uncertain, keep the original key and payload. A new
    // comment or decision must wait until that write has been resolved.
    if matches!(
        id,
        "review-comment"
            | "review-approve"
            | "review-reject"
            | "review-revise"
            | "review-correct"
            | "review-send"
    ) && desk(|d, _| d.retry.as_ref().is_some_and(|r| r["key"].is_string())) == Some(true)
    {
        by("content").set_scroll_top(0);
        notice("warning", "이전 요청의 저장 결과를 먼저 확인해 주세요.");
        return true;
    }
    match id {
        _ if id.starts_with("review-device-") => local::open(&id[14..]),
        "review-back" | "review-mine" => {
            desk(|d, w| {
                let mine = id == "review-mine"
                    || d.editor.is_some()
                    || d.file
                        .as_ref()
                        .is_some_and(|f| f.item.author == w.profile.member.user_id);
                *d = Desk {
                    tab: if mine { 4 } else { d.tab },
                    ..Default::default()
                };
            });
            refresh(Some(false));
            load_list();
        }
        "review-refresh" | "review-reload" => {
            let item = desk(|d, _| {
                d.editor
                    .as_ref()
                    .and_then(|e| e.id)
                    .or_else(|| d.file.as_ref().map(|f| f.item.id))
            })
            .flatten();
            if let Some(id) = item {
                dispatch(detail(id));
            } else if desk(|d, _| d.editor.is_some()) == Some(true) {
                desk(|d, _| {
                    *d = Desk {
                        tab: 4,
                        ..Default::default()
                    }
                });
                refresh(Some(false));
                load_list();
            } else {
                load_list();
            }
        }
        "review-retry" if connection::offline() => connection::poll(true),
        "review-retry" => {
            if let Some(req) = desk(|d, _| d.retry.clone()).flatten() {
                dispatch(req);
            }
        }
        "review-panel" => {
            assistant::close();
            change(false, |v| v.panel = true);
        }
        "review-new" => {
            let kinds:String=KINDS.iter().enumerate().map(|(i,(_,name))|format!(
                r#"<button class="item" id="review-kind-{i}"><span class="tile">{}</span><b class="item-text">{name}</b>{}</button>"#,icon("paper"),icon("chevron"))).collect();
            let mut choices = kinds;
            if desk(|_, w| w.profile.member.department_id.is_some() && !w.profile.read_only)
                == Some(true)
            {
                choices += &format!(
                    r#"<button class="item" id="expense-create"><span class="tile">{}</span><b class="item-text">지출 결의서</b>{}</button>"#,
                    icon("finance"),
                    icon("chevron")
                );
            }
            popup("서류 종류 선택", choices);
        }
        "review-write" | "review-preview" => {
            desk(|d, _| {
                if let Some(e) = &mut d.editor {
                    e.preview = id == "review-preview";
                }
            });
            refresh(None);
            if id == "review-write" {
                focus("review-body");
            }
        }
        "review-save" | "review-check" => save(id == "review-check"),
        "review-cancel" => dialog().close(),
        "review-comment" => commit("comment"),
        _ if id.starts_with("review-confirm-") => commit(&id[15..]),
        _ if id.starts_with("review-kind-") => {
            if let Some((key, _)) = id[12..].parse::<usize>().ok().and_then(|i| KINDS.get(i)) {
                dialog().close();
                desk(|d, w| {
                    let draft = Draft {
                        department_id: w.profile.member.department_id,
                        ..Default::default()
                    };
                    d.editor = Some(Editor {
                        kind: key.to_string(),
                        saved: draft.clone(),
                        draft,
                        ..Default::default()
                    });
                    d.message.clear();
                    d.error.clear();
                    d.retry = None;
                });
                refresh(Some(true));
                focus("review-title");
            }
        }
        _ if id.starts_with("review-tab-") => {
            if let Ok(i) = id[11..].parse::<usize>()
                && i < crate::reviews::TABS.len()
            {
                desk(|d, _| d.tab = i);
                refresh(None);
            }
        }
        _ if id.starts_with("review-open-") => {
            if let Ok(i) = id[12..].parse::<usize>()
                && let Some(doc) = desk(|d, _| d.rows.get(i).map(|r| r.id)).flatten()
            {
                dispatch(detail(doc));
            }
        }
        _ => prompt(&id[7..]),
    }
    true
}

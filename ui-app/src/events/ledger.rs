use super::*;
use crate::ledger::{Book, Desk, Detail, Filter, Proof, export};
use core_types::JournalEntryId;
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, HtmlSelectElement, Url};

pub(super) fn finance<T>(f: impl FnOnce(&mut Live) -> T) -> Option<T> {
    VIEW.with_borrow_mut(|s| {
        let v = s.as_mut()?;
        let Account::Server(live) = &mut v.account else {
            return None;
        };
        (v.page == 4).then(|| f(live))
    })
}
fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    finance(|live| live.ledger.as_mut().map(f)).flatten()
}
pub(super) fn current() -> Option<TermId> {
    finance(|l| l.space.profile.member.term_id)
}
fn outdated(generation: u64, term: TermId, result: &Result<Value, String>) -> bool {
    if REQUEST.get() != generation || current() != Some(term) || desk(|_| ()).is_none() {
        return true;
    }
    match result.as_ref().err().map(String::as_str) {
        Some("SESSION_EXPIRED") => expired(),
        Some("ACCESS_REVOKED") => {
            dialog().close();
            reload(term, false)
        }
        _ => return false,
    }
    true
}
pub(super) async fn call(term: TermId, request: Value) -> Result<Value, String> {
    api::call("documents", json!({"termId":term,"request":request})).await
}
fn refresh_results() {
    if let Some(body) = desk(|d| d.results())
        && document().get_element_by_id("lg-results").is_some()
    {
        by("lg-results").set_inner_html(&body)
    }
}
fn load(term: TermId, open: Option<JournalEntryId>) {
    let generation = invalidate();
    finance(|live| {
        let filter = live.ledger.take().map(|d| d.filter).unwrap_or_default();
        live.ledger = Some(Desk {
            filter,
            ..Desk::default()
        })
    });
    change(true, |v| v.panel = false);
    spawn_local(async move {
        let result = call(term, json!({"action":"ledger"})).await;
        if outdated(generation, term, &result) {
            return;
        }
        let book = result
            .ok()
            .and_then(|v| serde_json::from_value::<Book>(v).ok());
        desk(|d| {
            if book.is_none() {
                d.error = Some("장부를 불러오지 못했습니다. 새로고침을 누르세요.")
            } else if open.is_some() {
                d.notice = Some(
                    "정정 전표가 추가되었습니다. 원전표에서 두 기록을 모두 확인할 수 있습니다.",
                )
            }
            d.book = book;
        });
        change(true, |_| {});
        if let Some(id) = open {
            select(term, id, false)
        }
    })
}
fn paper(index: usize) {
    if let Some((title, body)) = desk(|d| {
        let doc = d.detail.as_ref()?.documents.get(index)?;
        Some((doc.title.clone(), doc.content()))
    })
    .flatten()
    {
        popup(&title, body);
        by("modal").set_scroll_top(0)
    }
}
fn select(term: TermId, id: JournalEntryId, show_doc: bool) {
    let generation = REQUEST.get();
    let Some((selected, reset)) = desk(|d| {
        let page = d.page;
        let old = d.filter.clone();
        d.select(id);
        (d.selected, page != d.page || old != d.filter)
    }) else {
        return;
    };
    if selected != Some(id) {
        refresh_results();
        return;
    }
    change(reset, |v| v.panel = true);
    if !reset {
        refresh_results()
    }
    if let Some(b) = document().get_element_by_id(&format!("lg-row-{id}")) {
        b.scroll_into_view_with_bool(false);
    }
    spawn_local(async move {
        let result = call(term, json!({"action":"ledger_entry","entry_id":id})).await;
        if outdated(generation, term, &result) || desk(|d| d.selected) != Some(Some(id)) {
            return;
        }
        let detail = result
            .ok()
            .and_then(|v| serde_json::from_value::<Detail>(v).ok())
            .filter(|d| d.id == id);
        desk(|d| {
            if detail.is_none() {
                d.error = Some("전표를 열 수 없습니다. 다시 선택하세요.")
            }
            d.detail = detail
        });
        change(false, |_| {});
        if show_doc {
            paper(0)
        }
    })
}
fn verify(term: TermId) {
    let generation = REQUEST.get();
    if desk(|d| {
        if d.checking {
            return false;
        }
        d.checking = true;
        d.proof = None;
        d.error = None;
        true
    }) != Some(true)
    {
        return;
    }
    label("lg-proof", "조직의 전체 전표와 봉인본을 검사하고 있습니다.");
    spawn_local(async move {
        let res = call(term, json!({"action":"verify_ledger"})).await;
        if outdated(generation, term, &res) {
            return;
        }
        let proof = res.ok().as_ref().and_then(Proof::parse);
        let status = desk(|d| {
            d.checking = false;
            d.proof = proof;
            if d.proof.is_none() {
                d.error = Some("검사를 완료하지 못했습니다. 연결을 확인하고 다시 검사하세요.")
            }
            d.proof_html()
        });
        if let Some(html) = status {
            by("lg-proof").set_inner_html(&html);
            if document().get_element_by_id("lg-results").is_some() {
                refresh_results()
            }
            change(false, |_| {});
        }
    })
}

fn confirm(term: TermId) {
    let date = input("lg-date").value();
    let reason = input("lg-reason").value().trim().to_string();
    if reason.is_empty() || date.is_empty() {
        return notice("lg-warning", "정정일과 사유를 입력하세요.");
    }
    let Some(job) = desk(|d| {
        let row = d.selected_row()?;
        if date < row.date || date > d.book.as_ref()?.today || d.correction().is_none() {
            return None;
        }
        let body = json!({"entry_id":row.id,"reason":reason,"date":date});
        let job = if let Some(previous) = &d.retry
            && previous["body"] == body
        {
            previous.clone()
        } else {
            json!({"action":"reverse","body":body,"key":reviews::request_key()?})
        };
        d.retry = Some(job.clone());
        d.sending = true;
        Some(job)
    })
    .flatten() else {
        return notice(
            "lg-warning",
            "원전표 날짜부터 오늘까지의 날짜를 선택하세요.",
        );
    };
    input("lg-date").set_disabled(true);
    input("lg-reason").set_disabled(true);
    label("lg-confirm", "기록 중…");
    let generation = REQUEST.get();
    spawn_local(async move {
        let result = call(term, job).await;
        if outdated(generation, term, &result) {
            return;
        }
        desk(|d| d.sending = false);
        if let Ok(data) = &result
            && let Ok(id) = serde_json::from_value::<JournalEntryId>(data["id"].clone())
        {
            dialog().close();
            load(term, Some(id));
            return;
        }
        if document().get_element_by_id("lg-warning").is_none() {
            return;
        }
        input("lg-date").set_disabled(false);
        input("lg-reason").set_disabled(false);
        label("lg-confirm", "정정 기록 확정");
        notice(
            "lg-warning",
            match result.as_ref().err().map(String::as_str) {
                Some("DOCUMENT_CONFLICT") => {
                    "마감된 달, 정정된 전표 또는 무결성 오류가 있는 장부입니다. 정정일을 확인하고 장부를 새로고침하세요."
                }
                Some("INVALID_DOCUMENT") => "정정일과 사유를 확인하세요.",
                _ => "처리 결과를 확인할 수 없습니다. 같은 내용으로 다시 시도하세요.",
            },
        );
    })
}
fn download(excel: bool) -> Result<(), &'static str> {
    let (count, bytes) = desk(|d| -> Result<_, &'static str> {
        let rows = d.filtered()?;
        let bytes = if excel {
            export::xlsx(&rows)?
        } else {
            export::csv(&rows)
        };
        Ok((rows.len(), bytes))
    })
    .ok_or("장부를 먼저 여세요.")??;
    let (ext, mime) = if excel {
        (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )
    } else {
        ("csv", "text/csv;charset=utf-8")
    };
    save_file(&bytes, mime, &format!("학생회_장부_{count}건.{ext}"))
}
pub(super) fn save_file(bytes: &[u8], mime: &str, name: &str) -> Result<(), &'static str> {
    let err = "파일을 저장하지 못했습니다.";
    let opt = BlobPropertyBag::new();
    opt.set_type(mime);
    let chunks = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence_and_options(&chunks, &opt).map_err(|_| err)?;
    let link = document()
        .create_element("a")
        .map_err(|_| err)?
        .unchecked_into::<HtmlAnchorElement>();
    let url = Url::create_object_url_with_blob(&blob).map_err(|_| err)?;
    link.set_download(name);
    link.set_href(&url);
    link.click();
    let _ = Url::revoke_object_url(&url);
    Ok(())
}
fn export_prompt() {
    let Some(result) = desk(|d| d.filtered().map(|rows| rows.len())) else {
        return;
    };
    let Ok(count) = result else {
        return refresh_results();
    };
    if count == 0 {
        desk(|d| d.error = Some("내보낼 전표가 없습니다."));
        return refresh_results();
    }
    popup(
        "장부 내보내기",
        format!(
            r#"<p>조회 조건에 맞는 전표 {count}건을 모두 저장합니다. 영수증 파일과 서류 본문은 포함하지 않습니다.</p>
        <div class="row"><button id="lg-csv">CSV 저장</button><button class="primary" id="lg-xlsx">엑셀 저장</button></div><p role="alert" hidden id="lg-export-error"></p>"#
        ),
    )
}
fn filter() {
    let pick = |id| by(id).unchecked_into::<HtmlSelectElement>().value();
    let filter = Filter {
        start: input("lg-start").value(),
        end: input("lg-end").value(),
        department: pick("lg-dept"),
        line: pick("lg-line"),
        min: input("lg-min").value(),
        max: input("lg-max").value(),
        query: input("lg-query").value(),
    };
    desk(|d| {
        d.filter = filter;
        d.page = 0;
        d.error = None;
        d.notice = None;
        d.selected = None;
        d.detail = None;
    });
    refresh_results();
    change(false, |v| v.panel = false);
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(&dialog(), "cancel", |e| {
        if desk(|d| d.sending) == Some(true) {
            e.prevent_default()
        }
    });
    listen(doc, "input", |e| {
        let Some(el) = target(&e) else { return };
        match el.id().as_str() {
            "lg-date" | "lg-reason" => notice("lg-warning", ""),
            "lg-start" | "lg-end" | "lg-dept" | "lg-line" | "lg-min" | "lg-max" | "lg-query" => {
                filter()
            }
            _ => {}
        }
    });
    listen(doc, "click", |e| {
        let Some(el) = target(&e) else { return };
        if el.closest("button").ok().flatten().is_some() {
            return;
        }
        if let Some(row) = el.closest("#lg-results tr[data-entry]").ok().flatten()
            && let Some(id) = row.get_attribute("data-entry").and_then(|v| v.parse().ok())
            && let Some(term) = current()
        {
            select(term, id, false)
        }
    })
}
pub(super) fn handle(id: &str) -> bool {
    if desk(|d| d.sending) == Some(true) {
        return !matches!(id, "maximize" | "minimize" | "close");
    }
    let Some(op) = id.strip_prefix("lg-") else {
        return false;
    };
    let Some(term) = current() else { return false };
    if matches!(op, "open" | "refresh") {
        load(term, None);
        return true;
    }
    if desk(|d| d.book.is_some()) != Some(true) && op != "budget" {
        return true;
    }
    let parse = |p: &str| op.strip_prefix(p)?.parse::<JournalEntryId>().ok();
    if let Some(entry) = parse("row-").or_else(|| parse("related-")) {
        select(term, entry, false)
    } else if let Some(entry) = parse("docrow-") {
        select(term, entry, true)
    } else if op.starts_with("link-") {
        if let Some(entry) = by(id)
            .get_attribute("data-entry")
            .and_then(|s| s.parse().ok())
        {
            select(term, entry, false)
        }
    } else if let Some(i) = op.strip_prefix("paper-").and_then(|s| s.parse().ok()) {
        paper(i)
    } else if let Some(r) = op.strip_prefix("receipt-").and_then(|s| s.parse().ok()) {
        receipts::from_ledger(r)
    } else {
        match op {
            "budget" => {
                finance(|l| l.ledger = None);
                budgets::load(false)
            }
            "verify" => verify(term),
            "export" => export_prompt(),
            "csv" | "xlsx" => match download(op == "xlsx") {
                Ok(()) => dialog().close(),
                Err(e) => notice("lg-export-error", e),
            },
            "reset" => {
                desk(|d| {
                    d.filter = Filter::default();
                    d.page = 0;
                    d.error = None;
                    d.notice = None;
                    d.selected = None;
                    d.detail = None;
                });
                change(true, |v| v.panel = false)
            }
            "next" | "prev" => {
                desk(|d| {
                    if op == "next" {
                        d.page += 1
                    } else {
                        d.page = d.page.saturating_sub(1)
                    }
                    d.selected = None;
                    d.detail = None;
                    d.error = None
                });
                refresh_results();
                change(false, |v| v.panel = false);
                by("content").set_scroll_top(0)
            }
            "reverse" => {
                if let Some(html) = desk(|d| d.correction()).flatten() {
                    popup("정정 기록 추가", html);
                    focus("lg-reason")
                }
            }
            "cancel" => dialog().close(),
            "confirm" => confirm(term),
            _ => {}
        }
    }
    true
}

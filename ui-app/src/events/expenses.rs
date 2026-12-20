use super::*;
use crate::expenses::{Attachment, Book, Form, Row};
use core_accounting::expense::Payment;
use core_types::{DocumentId, DocumentVersionId, Money};
use web_sys::HtmlSelectElement;

#[derive(Default)]
struct Panel {
    book: Option<Book>,
    form: Option<Form>,
    busy: bool,
    request: Option<Value>,
}
thread_local! {
    static PANEL:RefCell<Panel>=RefCell::default();
    static SEQ:Cell<u64>=const{Cell::new(0)};
}
pub(super) fn reset() {
    precheck::sync(true, None);
    SEQ.set(SEQ.get().wrapping_add(1));
    PANEL.set(Panel::default());
}

pub(super) fn bind(doc: &web_sys::Document) {
    listen(&dialog(), "cancel", |e| {
        if PANEL.with_borrow(|p| p.busy) {
            e.prevent_default();
        } else {
            reset();
        }
    });
    listen(doc, "input", |e| {
        if target(&e)
            .is_some_and(|el| el.id().starts_with("expense-") && el.id() != "expense-upload")
        {
            PANEL.with_borrow_mut(|p| {
                if let (Some(book), Some(f)) = (&p.book, &mut p.form) {
                    precheck::edited(true);
                    capture(f);
                    validate(f, book);
                }
            });
        }
    });
    listen(doc, "change", |e| {
        if target(&e).is_some_and(|el| el.id() == "expense-upload") {
            upload();
        }
    });
}

fn capture(f: &mut Form) {
    match f.step {
        0 => {
            f.title = input("expense-title").value();
            f.purpose = input("expense-purpose").value();
            f.date = input("expense-date").value();
        }
        2 => {
            for (i, row) in f.rows.iter_mut().enumerate() {
                row.name = input(&format!("expense-name-{i}")).value();
                row.price = input(&format!("expense-price-{i}")).value();
                row.quantity = input(&format!("expense-qty-{i}")).value();
                row.vendor = input(&format!("expense-vendor-{i}")).value();
            }
        }
        3 => {
            f.disclosure = input("expense-disclosure").value();
            if let Some(p) = by("expense-payment")
                .unchecked_into::<HtmlSelectElement>()
                .value()
                .parse::<usize>()
                .ok()
                .and_then(|i| Payment::ALL.get(i))
            {
                f.payment = *p;
            }
        }
        _ => {}
    }
}

fn validate(f: &Form, book: &Book) {
    if f.step == 2 {
        let mut sum = Some(Money::ZERO);
        for (i, row) in f.rows.iter().enumerate() {
            let cost = row.item().amount().ok();
            label(
                &format!("expense-cost-{i}"),
                &cost.map_or_else(|| "—".into(), |v| v.to_string()),
            );
            sum = sum.and_then(|s| s.checked_add(cost?).ok());
        }
        label(
            "expense-total",
            &sum.map_or_else(|| "—".into(), |v| v.to_string()),
        );
    }
    let error = f.check(book, f.step).err();
    if f.step == 3 {
        let attachment = if f.quote.is_some() {
            "견적서 첨부 완료"
        } else {
            "견적서 미첨부 · 결재자에게 표시됩니다."
        };
        attr(
            "expense-check",
            "aria-invalid",
            if error.is_some() { "true" } else { "false" },
        );
        label(
            "expense-check",
            &format!(
                "{} · {attachment}",
                error
                    .as_deref()
                    .unwrap_or("기본 정보, 품목, 예산 잔액과 신고 입력 확인 완료")
            ),
        );
    }
    let key = f.subject(book).and_then(|subject| {
        VIEW.with_borrow(|s| {
            if connection::offline() {
                return None;
            }
            Some((
                s.as_ref()?.account.live()?.space.profile.member.term_id,
                subject,
            ))
        })
    });
    precheck::sync(true, key);
    by("expense-next")
        .unchecked_into::<web_sys::HtmlButtonElement>()
        .set_disabled(error.is_some());
    notice(
        "expense-error",
        if f.step == 2 {
            error.as_deref().unwrap_or_default()
        } else {
            ""
        },
    );
}
fn render() {
    PANEL.with_borrow(|p| {
        let Some(book) = &p.book else {
            return;
        };
        if let Some(f) = &p.form {
            popup(
                if f.step == 4 {
                    "결의서 제출 확인"
                } else {
                    "지출 결의서 작성"
                },
                f.render(book),
            );
            validate(f, book);
        } else {
            popup("지출 결의", book.view());
        }
    });
    by("modal").set_scroll_top(0);
}
fn access(term: TermId, result: &Result<Value, String>) -> bool {
    match result.as_ref().err().map(String::as_str) {
        Some("SESSION_EXPIRED") => expired(),
        Some("ACCESS_REVOKED") => reload(term, false),
        _ => return true,
    }
    false
}

fn open(term: TermId, create: bool, revise: Option<DocumentId>) {
    reset();
    let seq = SEQ.get();
    popup(
        "지출 결의",
        r#"<p role="status" id="expense-loading">신청 내역과 잔액을 확인하고 있습니다.</p>"#.into(),
    );
    spawn_local(async move {
        let result = api::call(
            "documents",
            json!({"termId":term,"request":{"action":"expenses"}}),
        )
        .await;
        if seq != SEQ.get() || !dialog().open() || !access(term, &result) {
            return;
        }
        let Some(book) = result
            .ok()
            .and_then(|v| serde_json::from_value::<Book>(v).ok())
        else {
            popup("지출 결의",r#"<p role="alert">내역을 불러오지 못했습니다.</p><button id="expense-list-open">다시 시도</button>"#.into());
            return;
        };
        let form = if book.can_submit {
            if let Some(id) = revise {
                book.requests
                    .iter()
                    .find(|r| r.document_id == id)
                    .and_then(Form::revise)
            } else {
                create.then(Form::new)
            }
        } else {
            None
        };
        PANEL.set(Panel {
            book: Some(book),
            form,
            ..Panel::default()
        });
        render();
    });
}

fn upload() {
    let Some(file) = input("expense-upload").files().and_then(|list| list.get(0)) else {
        return;
    };
    let name = file.name();
    PANEL.with_borrow_mut(|p| {
        if let Some(f) = &mut p.form {
            capture(f);
            f.quote = None;
        }
    });
    let lower = name.to_ascii_lowercase();
    if file.size() > 104857600.
        || name.chars().count() > 160
        || ![".png", ".jpg", ".jpeg", ".pdf"]
            .iter()
            .any(|e| lower.ends_with(e))
    {
        render();
        notice(
            "expense-error",
            "100MB 이하의 PDF, PNG, JPG 파일을 선택하세요.",
        );
        return;
    }
    let seq = SEQ.get();
    PANEL.with_borrow_mut(|p| p.busy = true);
    popup(
        "견적서 첨부",
        "<p role=\"status\">견적서를 읽는 중입니다.</p>".into(),
    );
    spawn_local(async move {
        let data = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        if SEQ.get() != seq {
            return;
        }
        let bytes = data
            .ok()
            .map(|v| js_sys::Uint8Array::new(&v).to_vec())
            .unwrap_or_default();
        let valid = if lower.ends_with(".pdf") {
            bytes.starts_with(b"%PDF-")
        } else if lower.ends_with(".png") {
            bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        } else {
            bytes.starts_with(b"\xff\xd8\xff")
        };
        PANEL.with_borrow_mut(|p| {
            p.busy = false;
            if valid && let Some(f) = &mut p.form {
                precheck::edited(true);
                f.quote = Some(Attachment {
                    name,
                    data: data_encoding::BASE64.encode(&bytes),
                });
            }
        });
        render();
        if !valid {
            notice(
                "expense-error",
                "파일 형식을 확인할 수 없습니다. 견적서를 다시 선택하세요.",
            );
        }
    });
}

fn download(term: TermId, id: DocumentId, version: DocumentVersionId) {
    let seq = SEQ.get();
    spawn_local(async move {
        let res = api::call(
            "documents",
            json!({"termId":term,"request":{"action":"quote","id":id,"version":version}}),
        )
        .await;
        if seq != SEQ.get() || !access(term, &res) {
            return;
        }
        let Ok(data) = res else {
            notice("warning", "견적서를 받지 못했습니다.");
            return;
        };
        let (Some(name), Some(bytes)) = (data["name"].as_str(), data["data"].as_str()) else {
            return;
        };
        let Ok(a) = document().create_element("a") else {
            return;
        };
        let a = a.unchecked_into::<web_sys::HtmlAnchorElement>();
        a.set_download(name);
        a.set_href(&format!("data:application/octet-stream;base64,{bytes}"));
        a.click();
    });
}

fn send(term: TermId) {
    let Some(request) = PANEL.with_borrow_mut(|p| {
        if p.request.is_none() {
            let body = p.form.as_ref()?.payload(p.book.as_ref()?).ok()?;
            p.request =
                Some(json!({"action":"submit_expense","body":body,"key":reviews::request_key()?}));
        }
        p.busy = true;
        p.request.take()
    }) else {
        notice("expense-error", "제출 내용을 확인하세요.");
        return;
    };
    let seq = SEQ.get();
    label("expense-next", "제출 중…");
    spawn_local(async move {
        let result = api::call("documents", json!({"termId":term,"request":request})).await;
        if seq != SEQ.get() || !access(term, &result) {
            return;
        }
        PANEL.with_borrow_mut(|p| p.busy = false);
        match result {
            Ok(data) => {
                let Ok(id) = serde_json::from_value::<DocumentId>(data["id"].clone()) else {
                    return;
                };
                reset();
                dialog().close();
                invalidate();
                reviews::open_notification(id);
            }
            Err(e) if e == "BUDGET_EXCEEDED" || e == "DOCUMENT_CONFLICT" => {
                popup("결의서 제출 보류",r#"<p role="alert">예산 잔액이나 결재 상태가 바뀌었습니다. 최신 내역을 확인한 뒤 다시 작성하세요.</p><button id="expense-list-open">지출 결의 목록</button>"#.into());
            }
            Err(e) if e == "INVALID_DOCUMENT" => {
                label("expense-next", "결재 요청");
                notice("expense-error", "입력 내용과 첨부 파일을 확인하세요.");
            }
            Err(_) => {
                PANEL.with_borrow_mut(|p| p.request = Some(request));
                label("expense-next", "다시 시도");
                visible("expense-prev", false);
                notice(
                    "expense-error",
                    "서버의 응답을 받지 못했습니다. 같은 요청으로 다시 시도하세요.",
                );
            }
        }
    });
}

fn index(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse().ok()
}

pub(super) fn handle(id: &str) -> bool {
    if PANEL.with_borrow(|p| p.busy) {
        return !matches!(id, "minimize" | "maximize" | "close");
    }
    if id == "dismiss" {
        reset();
        return false;
    }
    if !id.starts_with("expense-") {
        return false;
    }
    let Some((term, doc)) = VIEW.with_borrow(|s| {
        let live = s.as_ref()?.account.live()?;
        Some((
            live.space.profile.member.term_id,
            live.reviews.file.as_ref().map(|f| f.item.id),
        ))
    }) else {
        return false;
    };
    match id {
        "expense-list-open" => open(term, false, None),
        "expense-create" => open(term, true, None),
        "expense-revise" => open(term, true, doc),
        _ if id.starts_with("expense-quote-") => {
            if let (Some(id), Ok(version)) = (doc, id["expense-quote-".len()..].parse()) {
                download(term, id, version);
            }
        }
        _ if id.starts_with("expense-view-") => {
            if let Some(document) = PANEL.with_borrow(|p| {
                Some(
                    p.book
                        .as_ref()?
                        .requests
                        .get(index(id, "expense-view-")?)?
                        .document_id,
                )
            }) {
                reset();
                dialog().close();
                invalidate();
                reviews::open_notification(document);
            }
        }
        _ => {
            let submit = PANEL.with_borrow_mut(|p| {
                let Some(book) = p.book.as_ref() else {
                    return false;
                };
                if id == "expense-new" && book.can_submit {
                    p.form = Some(Form::new());
                    return false;
                }
                if let Some(i) = index(id, "expense-again-")
                    && book.can_submit
                {
                    p.form = book.requests.get(i).and_then(Form::revise);
                    return false;
                }
                let Some(f) = &mut p.form else {
                    return false;
                };
                capture(f);
                if id == "expense-next" && f.check(book, f.step).is_ok() {
                    if f.step == 4 {
                        return true;
                    }
                    f.step += 1;
                } else if id == "expense-prev" {
                    f.step = f.step.saturating_sub(1);
                } else if id == "expense-clear" {
                    f.quote = None;
                } else if id == "expense-add" && f.rows.len() < 50 {
                    f.rows.push(Row::new());
                } else if let Some(i) = index(id, "expense-remove-")
                    && f.rows.len() > 1
                    && i < f.rows.len()
                {
                    f.rows.remove(i);
                } else if let Some(i) = index(id, "expense-line-") {
                    f.selected = book.lines.get(i).map(|l| l.id);
                }
                false
            });
            if submit {
                send(term);
            } else {
                render();
            }
        }
    }
    true
}

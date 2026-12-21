use super::*;
use crate::receipts::{Queue, Settlement, comparison, delta, suggestions, upload_form};
#[cfg(feature = "mobile")]
mod camera;
use core_types::{ExpenseId, Money, ReceiptId};
use web_sys::{DragEvent, File, HtmlAnchorElement, HtmlSelectElement};

#[derive(Default)]
struct Panel {
    #[cfg(feature = "mobile")]
    camera: Option<camera::State>,
    queue: Option<Queue>,
    settlement: Option<Settlement>,
    tab: usize,
    selected: Option<ReceiptId>,
    file: Option<(String, String)>,
    busy: bool,
    retry: Option<Value>,
    dirty: bool,
}
thread_local! {
    static PANEL:RefCell<Panel>=RefCell::default();
    static SEQ:Cell<u64>=const{Cell::new(0)};
}
pub(super) fn reset() {
    #[cfg(feature = "mobile")]
    camera::clear();
    SEQ.set(SEQ.get().wrapping_add(1));
    PANEL.set(Panel::default());
}
fn close() {
    let refresh = PANEL.with_borrow(|p| p.dirty);
    reset();
    if refresh && VIEW.with_borrow(|v| v.as_ref().is_some_and(|s| s.page == 4)) {
        budgets::load(false)
    }
    if refresh && calendar::active() {
        calendar::load()
    }
}
pub(super) fn from_calendar(id: ExpenseId) {
    reset();
    read(Some(id), "")
}
fn term() -> Option<TermId> {
    VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.term_id))
}
fn show(title: &str, html: String) {
    popup(
        title,
        format!(
            r#"<section id="rc" class="expense">{html}<p id="rc-error" role="alert" hidden></p></section>"#
        ),
    );
    by("modal").set_scroll_top(0);
}
fn error(msg: &str) {
    if document().get_element_by_id("rc-error").is_some() {
        notice("rc-error", msg)
    }
}
fn busy(on: bool) {
    PANEL.with_borrow_mut(|p| p.busy = on);
    attr("rc", "aria-busy", if on { "true" } else { "false" });
}
fn render() {
    PANEL.with_borrow(|p| {
        if let Some(s) = &p.settlement {
            show("지출 정산", s.render())
        } else if let Some(q) = &p.queue {
            if let Some(r) = q.receipts.iter().find(|r| Some(r.id) == p.selected) {
                show("증빙 대조", comparison(q, r))
            } else {
                show("증빙함", q.render(p.tab))
            }
        }
    })
}
fn selected() -> Option<ReceiptId> {
    PANEL.with_borrow(|p| p.selected)
}
fn expense() -> Option<ExpenseId> {
    PANEL.with_borrow(|p| {
        p.settlement.as_ref().map(|s| s.id).or_else(|| {
            p.queue
                .as_ref()?
                .receipts
                .iter()
                .find(|r| Some(r.id) == p.selected)
                .map(|r| r.expense_id)
        })
    })
}
fn select(id: &str) -> String {
    by(id).unchecked_into::<HtmlSelectElement>().value()
}
fn field(id: &str) -> String {
    input(id).value().trim().to_string()
}
fn current(seq: u64) -> bool {
    seq == SEQ.get() && dialog().open() && document().get_element_by_id("rc").is_some()
}
async fn call(term: TermId, seq: u64, request: Value) -> Option<Value> {
    let result = api::call("documents", json!({"termId":term,"request":request})).await;
    if !current(seq) {
        return None;
    }
    match result {
        Ok(value) => Some(value),
        Err(e) => {
            busy(false);
            match e.as_str() {
                "SESSION_EXPIRED" => expired(),
                "ACCESS_REVOKED" => {
                    reset();
                    dialog().close();
                    reload(term, false)
                }
                "DOCUMENT_CONFLICT" => error(
                    "처리 상태와 증빙, 보관 위치를 다시 확인하세요. 기장하려면 장부를 개시하고 시작일 이후의 지출인지 확인하세요.",
                ),
                "BUDGET_EXCEEDED" => error("초과한 금액을 예약할 예산이 부족합니다."),
                "INVALID_DOCUMENT" => error("번호, 사유, 증빙 합계와 입력값을 다시 확인하세요."),
                _ => error("연결이 끊겼습니다. 같은 작업을 다시 시도하세요."),
            }
            None
        }
    }
}
fn read(x: Option<ExpenseId>, message: &'static str) {
    let Some(term) = term() else { return };
    let seq = SEQ.get();
    let route = if let Some(id) = x {
        json!({"op":"expense","expense_id":id})
    } else {
        json!({"op":"queue"})
    };
    show(
        "정산과 증빙",
        "<p>최신 내역을 불러오고 있습니다.</p>".into(),
    );
    busy(true);
    spawn_local(async move {
        let Some(data) = call(term, seq, json!({"action":"evidence","evidence":route})).await
        else {
            return;
        };
        busy(false);
        let mut view = None;
        if let Some(id) = x {
            let Some(s) = serde_json::from_value::<Settlement>(data)
                .ok()
                .filter(|s| s.id == id)
            else {
                return error("정산 내역을 확인하지 못했습니다.");
            };
            PANEL.with_borrow_mut(|p| {
                p.settlement = Some(s);
                p.selected = None
            });
        } else {
            let Ok(q) = serde_json::from_value::<Queue>(data) else {
                return error("증빙 목록을 확인하지 못했습니다.");
            };
            PANEL.with_borrow_mut(|p| {
                if let Some(item) = q.receipts.iter().find(|r| Some(r.id) == p.selected) {
                    p.tab = item.tab();
                    view = Some(item.id);
                }
                p.queue = Some(q);
            });
        }
        render();
        if let Some(id) = view {
            original(id, false)
        }
        if !message.is_empty() {
            let _ = by("rc").insert_adjacent_html(
                "afterbegin",
                &format!(r#"<p class="expense-check" role="status">{message}</p>"#),
            );
        }
    });
}
fn write(route: Value, body: Value, message: &'static str) {
    let Some(term) = term() else { return };
    let seq = SEQ.get();
    let mut request = json!({"action":"evidence","evidence":route,"body":body});
    let key = PANEL
        .with_borrow(|p| {
            p.retry
                .as_ref()
                .filter(|old| old["evidence"] == route && old["body"] == request["body"])
                .map(|old| old["key"].clone())
        })
        .or_else(|| reviews::request_key().map(Value::String));
    let Some(key) = key else {
        return error("요청 번호를 만들지 못했습니다.");
    };
    request["key"] = key;
    PANEL.with_borrow_mut(|p| p.retry = Some(request.clone()));
    busy(true);
    error("처리 중입니다.");
    spawn_local(async move {
        let Some(_result) = call(term, seq, request).await else {
            return;
        };
        #[cfg(feature = "mobile")]
        if camera::active() {
            camera::success(&_result);
            return;
        }
        let x = PANEL.with_borrow_mut(|p| {
            p.dirty = true;
            p.retry = None;
            p.file = None;
            p.settlement.as_ref().map(|s| s.id)
        });
        read(x, message);
    });
}

fn preview(name: &str, data: &str) {
    let lower = name.to_ascii_lowercase();
    let html = if lower.ends_with(".pdf") {
        r#"<div class="rc-pdf">PDF 원본<br>파일을 내려받아 출력물과 대조하세요.</div>"#
    } else {
        r#"<div class="rc-image"><img id="rc-image" alt="영수증 원본"></div>
        <div class="rc-inline"><button id="rc-zoom">확대 / 축소</button><button id="rc-turn">90° 회전</button></div>"#
    };
    by("rc-preview").set_inner_html(&format!(
        r#"{html}<a id="rc-download">원본 내려받기 · {}</a>"#,
        crate::view::plain(name)
    ));
    if !lower.ends_with(".pdf") {
        let mime = if lower.ends_with(".png") {
            "png"
        } else {
            "jpeg"
        };
        attr(
            "rc-image",
            "src",
            &format!("data:image/{mime};base64,{data}"),
        );
    }
    let anchor = by("rc-download").unchecked_into::<HtmlAnchorElement>();
    anchor.set_download(name);
    anchor.set_href(&format!("data:application/octet-stream;base64,{data}"));
}
pub(super) fn from_ledger(id: ReceiptId) {
    reset();
    show("장부 증빙 원본", r#"<div id="rc-preview"></div>"#.into());
    original(id, false)
}
fn original(id: ReceiptId, source: bool) {
    let Some(term) = term() else { return };
    if source {
        show(
            "영수증 원본",
            r#"<button id="rc-back">← 정산 내역</button><div id="rc-preview"></div>"#.into(),
        );
    }
    busy(true);
    let seq = SEQ.get();
    spawn_local(async move {
        let Some(data) = call(
            term,
            seq,
            json!({"action":"evidence","evidence":{"op":"original","receipt_id":id}}),
        )
        .await
        else {
            return;
        };
        busy(false);
        let (Some(name), Some(bytes)) = (data["name"].as_str(), data["data"].as_str()) else {
            return error("원본을 열 수 없습니다.");
        };
        if PANEL.with_borrow(|p| {
            p.queue
                .as_ref()
                .is_some_and(|q| q.receipts.iter().any(|r| r.id == id && r.filename != name))
        }) {
            return error("증빙 정보와 파일 이름이 일치하지 않습니다.");
        }
        preview(name, bytes);
    });
}

const FIELDS: [&str; 3] = ["rc-date", "rc-vendor", "rc-amount"];
fn acknowledge(id: &str) {
    class(id, "rc-auto", false);
    if let Some(b) = document().get_element_by_id(&format!("rc-check-{id}")) {
        b.remove()
    }
    if FIELDS
        .iter()
        .all(|f| !by(f).class_list().contains("rc-auto"))
    {
        label("rc-ocr", "입력한 세 항목을 원본과 대조하세요.")
    }
    input("rc-verified").set_checked(false);
}
fn choose(file: File) {
    let name = file.name();
    let lower = name.to_ascii_lowercase();
    if file.size() > 104857600.
        || file.size() == 0.
        || name.chars().count() > 160
        || ![".pdf", ".png", ".jpg", ".jpeg"]
            .iter()
            .any(|s| lower.ends_with(s))
    {
        return error("100MB 이하의 PDF, PNG, JPG 파일을 선택하세요.");
    }
    let seq = SEQ.get();
    busy(true);
    error("");
    for f in FIELDS {
        input(f).set_value("");
        acknowledge(f)
    }
    for f in ["rc-corners", "rc-sharp", "rc-verified"] {
        input(f).set_checked(false)
    }
    PANEL.with_borrow_mut(|p| p.file = None);
    label("rc-preview", "");
    label("rc-ocr", "원본을 읽고 있습니다.");
    spawn_local(async move {
        let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        if !current(seq) {
            return;
        }
        let bytes = buffer
            .ok()
            .map(|v| js_sys::Uint8Array::new(&v).to_vec())
            .unwrap_or_default();
        let pdf = lower.ends_with(".pdf");
        let signature = if pdf {
            bytes.starts_with(b"%PDF-")
        } else if lower.ends_with(".png") {
            bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        } else {
            bytes.starts_with(b"\xff\xd8\xff")
        };
        if !signature {
            busy(false);
            label("rc-ocr", "원본 파일을 다시 선택하세요.");
            return error("파일 형식을 확인하세요.");
        }
        let data = data_encoding::BASE64.encode(&bytes);
        preview(&name, &data);
        let kind = by("rc-kind").unchecked_into::<HtmlSelectElement>();
        kind.set_value(if pdf { "electronic" } else { "photo" });
        kind.set_disabled(pdf);
        visible("rc-quality", !pdf);
        let lines: Vec<String> = if pdf {
            vec![]
        } else {
            api::call("receipt_text", json!({"data":data}))
                .await
                .ok()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        };
        if !current(seq) {
            return;
        }
        let mut found = false;
        for (id, value) in FIELDS.into_iter().zip(suggestions(&lines)) {
            if value.is_empty() || !field(id).is_empty() {
                continue;
            }
            found = true;
            input(id).set_value(&value);
            class(id, "rc-auto", true);
            let _ = by(id).insert_adjacent_html(
                "afterend",
                &format!(r#"<button class="text-button" id="rc-check-{id}">인식값 확인</button>"#),
            );
        }
        label(
            "rc-ocr",
            if found {
                "자동 인식, 확인 필요 · 노란 항목마다 확인하거나 수정하세요."
            } else if pdf {
                "전자 원본을 출력하고 아래 항목을 직접 입력하세요."
            } else {
                "자동 인식된 값이 없습니다. 직접 입력하세요."
            },
        );
        PANEL.with_borrow_mut(|p| p.file = Some((name, data)));
        busy(false);
    })
}
fn upload() {
    let electronic =
        document().get_element_by_id("rc-kind").is_some() && select("rc-kind") == "electronic";
    let corners = input("rc-corners").checked();
    let sharp = input("rc-sharp").checked();
    if !electronic && !(corners && sharp) {
        return error("네 모서리와 글씨가 선명하게 보이도록 다시 촬영하세요.");
    }
    if FIELDS
        .iter()
        .any(|f| by(f).class_list().contains("rc-auto"))
        || !input("rc-verified").checked()
    {
        return error("날짜, 상호와 금액을 원본과 대조하고 확인란을 선택하세요.");
    }
    if core_accounting::expense::planned_date(&field("rc-date")).is_none()
        || field("rc-vendor").is_empty()
        || field("rc-amount").parse::<Money>().is_err()
    {
        return error("결제일, 상호와 결제 금액을 확인하세요.");
    }
    let mut body = json!({"verified":true,"electronic":electronic,"all_corners":corners,"sharp":sharp,
        "spent_on":field("rc-date"),"vendor":field("rc-vendor"),"amount":field("rc-amount")});
    #[cfg(feature = "mobile")]
    if camera::active() {
        return camera::submit(body);
    }
    let Some(id) = expense() else { return };
    let Some(file) = PANEL.with_borrow(|p| {
        p.file
            .as_ref()
            .map(|(name, data)| json!({"name":name,"data":data}))
    }) else {
        return error("영수증 파일을 선택하세요.");
    };
    body["file"] = file;
    write(
        json!({"op":"upload","expense_id":id}),
        body,
        "증빙 번호가 발급되었습니다. 종이 원본 또는 출력물에 번호를 적으세요.",
    );
}

pub(super) fn bind(doc: &web_sys::Document) {
    listen(&dialog(), "cancel", |e| {
        if PANEL.with_borrow(|p| p.busy) {
            e.prevent_default()
        } else {
            close()
        }
    });
    listen(doc, "input", |e| {
        let Some(el) = target(&e) else { return };
        let id = el.id();
        if id == "rc-actual" {
            PANEL.with_borrow(|p| {
                if let Some(s) = &p.settlement {
                    label("rc-delta", &delta(&s.approved, &field(&id)))
                }
            })
        } else if FIELDS.contains(&id.as_str()) {
            acknowledge(&id)
        }
    });
    listen(doc, "change", |e| {
        if let Some(el) = target(&e) {
            match el.id().as_str() {
                "rc-file" if let Some(file) = input("rc-file").files().and_then(|s| s.get(0)) => {
                    choose(file)
                }
                "rc-kind" => visible("rc-quality", select("rc-kind") == "photo"),
                _ => {}
            }
        }
    });
    for kind in ["dragover", "drop"] {
        listen(doc, kind, move |e| {
            if document().get_element_by_id("rc-drop").is_none() {
                return;
            }
            e.prevent_default();
            if kind == "drop"
                && !PANEL.with_borrow(|p| p.busy)
                && let Some(file) = e
                    .dyn_ref::<DragEvent>()
                    .and_then(|d| d.data_transfer())
                    .and_then(|d| d.files())
                    .and_then(|s| s.get(0))
            {
                choose(file)
            }
        })
    }
}

pub(super) fn handle(id: &str) -> bool {
    if PANEL.with_borrow(|p| p.busy) {
        return !matches!(id, "minimize" | "maximize" | "close");
    }
    if id == "dismiss" {
        close();
        return false;
    }
    #[cfg(feature = "mobile")]
    if camera::handle(id) {
        return true;
    }
    let Some(action) = id.strip_prefix("rc-") else {
        return false;
    };
    let receipt = |prefix: &str| action.strip_prefix(prefix)?.parse::<ReceiptId>().ok();
    let number = |prefix: &str| action.strip_prefix(prefix)?.parse::<usize>().ok();
    if let Some(x) = action.strip_prefix("expense-").and_then(|v| v.parse().ok()) {
        expenses::reset();
        reset();
        read(Some(x), "");
    } else if let Some(tab) = number("tab-") {
        PANEL.with_borrow_mut(|p| {
            p.tab = tab;
            p.selected = None
        });
        render();
    } else if let Some(i) = number("print-") {
        if let Some(index) = PANEL.with_borrow(|p| p.queue.as_ref()?.print(i)) {
            show("증빙철 표지·색인", index)
        }
    } else if let Some(r) = receipt("view-") {
        PANEL.with_borrow_mut(|p| p.selected = Some(r));
        render();
        original(r, false)
    } else if let Some(r) = receipt("source-") {
        original(r, true)
    } else if let Some(r) = receipt("deliver-") {
        let no = field(&format!("rc-no-{r}"));
        if PANEL.with_borrow(|p| {
            p.settlement.as_ref().is_some_and(|s| {
                s.receipts
                    .iter()
                    .any(|item| item.id == r && item.number == no)
            })
        }) {
            write(
                json!({"op":"deliver","receipt_id":r}),
                json!({"number":no}),
                "원본 제출을 기록했습니다.",
            )
        } else {
            error("종이에 적은 번호와 화면의 증빙 번호를 다시 확인하세요.")
        }
    } else if let Some(r) = receipt("exclude-") {
        PANEL.with_borrow_mut(|p| p.selected = Some(r));
        show("증빙 등록 취소",r#"<p>선택한 증빙을 정산 금액에서 제외합니다. 기존 번호와 원본은 보존됩니다.</p>
          <label>제외 사유<input id="rc-exclusion" maxlength="500" placeholder="예시) 같은 영수증을 두 번 등록했습니다."></label>
          <footer><button id="rc-back">돌아가기</button><button id="rc-omit" class="primary">정산에서 제외</button></footer>"#.into())
    } else if let Some(r) = receipt("loss-") {
        PANEL.with_borrow_mut(|p| p.selected = Some(r));
        show("원본 분실 사유서",r#"<p>학회장과 부학회장의 공동 결재 후에만 종이 원본 없이 확정할 수 있습니다.</p>
          <label>분실 경위<input maxlength="500" id="rc-lost-reason"></label><footer><button id="rc-back">취소</button>
          <button class="primary" id="rc-lost">공동 결재 요청</button></footer>"#.into())
    } else if let Some(f) = action.strip_prefix("check-") {
        acknowledge(f)
    } else if let Some(i) = action
        .strip_prefix("pass-")
        .or_else(|| action.strip_prefix("fail-"))
    {
        write(
            json!({"op":"inspect"}),
            json!({"inspection_id":i,"matched":action.starts_with("pass-"),"note":field(&format!("rc-note-{i}"))}),
            "점검 결과를 기록했습니다.",
        )
    } else {
        match action {
            "queue" => {
                reset();
                read(None, "")
            }
            "back" => {
                PANEL.with_borrow_mut(|p| {
                    p.selected = None;
                    p.file = None;
                    p.retry = None
                });
                render()
            }
            "add" => show("영수증 추가", upload_form()),
            "upload" => upload(),
            "paper" => {
                let _ = window().print();
            }
            "zoom" => {
                let _ = by("rc-image").class_list().toggle("zoom");
            }
            "turn" => {
                let image = by("rc-image");
                let turn = image
                    .get_attribute("data-turn")
                    .and_then(|n| n.parse::<u8>().ok())
                    .unwrap_or(0);
                attr("rc-image", "data-turn", &((turn + 1) % 4).to_string());
            }
            "settle" => {
                let actual = field("rc-actual");
                let reason = field("rc-reason");
                let extra = PANEL.with_borrow(|p| {
                    p.settlement.as_ref().is_some_and(|s| {
                        actual.parse::<Money>().ok() != s.approved.parse::<Money>().ok()
                    })
                });
                if extra && reason.is_empty() {
                    error("결의 금액과 다른 이유를 적어 주세요.")
                } else {
                    write(
                        json!({"op":"settle","expense_id":expense()}),
                        json!({"actual":actual,"reason":reason}),
                        "정산을 제출했습니다.",
                    )
                }
            }
            "omit" => write(
                json!({"op":"exclude","receipt_id":selected()}),
                json!({"reason":field("rc-exclusion")}),
                "정산에서 제외했습니다. 원본과 제외 이력은 보존됩니다.",
            ),
            "lost" => write(
                json!({"op":"lost","receipt_id":selected()}),
                json!({"reason":field("rc-lost-reason")}),
                "분실 사유서를 결재함에 제출했습니다.",
            ),
            "confirm" => {
                let b = select("rc-binder");
                if b.is_empty() {
                    error("종이 원본을 보관할 증빙철을 선택하세요.")
                } else if !field("rc-mismatch-reason").is_empty() {
                    error("불일치 사유를 확인하세요.")
                } else if document().get_element_by_id("rc-download").is_none() {
                    error("원본 파일을 다시 열어 확인하세요.")
                } else {
                    write(
                        json!({"op":"confirm","receipt_id":selected()}),
                        json!({"binder_id":b}),
                        "원본 확인을 기록했습니다.",
                    )
                }
            }
            "mismatch" => write(
                json!({"op":"mismatch","receipt_id":selected()}),
                json!({"reason":field("rc-mismatch-reason")}),
                "불일치 사유를 기록했습니다. 이 증빙은 정산에서 제외됩니다.",
            ),
            "finalize" => write(
                json!({"op":"finalize","expense_id":expense()}),
                json!({}),
                "정산을 확정하고 장부에 반영했습니다.",
            ),
            "bind" => write(
                json!({"op":"bind"}),
                json!({"semester":select("rc-semester").parse::<u8>().ok(),
                "volume":field("rc-volume").parse::<i32>().ok(),"location":field("rc-location")}),
                "새 증빙철을 추가했습니다.",
            ),
            "sample" => write(
                json!({"op":"sample"}),
                json!({"count":field("rc-count").parse::<i32>().ok()}),
                "표본을 추출했습니다. 실물을 확인하고 결과를 기록하세요.",
            ),
            _ => {}
        }
    }
    true
}

use super::ledger::{call, current, finance};
use super::*;
use crate::bank::{Desk, Detail, Overview, Preview, import};
use core_accounting::bank::{Action, Columns};
use core_types::StatementId;
use web_sys::HtmlSelectElement;

fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    finance(|live| live.bank.as_mut().map(f)).flatten()
}
fn draw() {
    change(true, |v| v.panel = false)
}
fn valid(g: u64, term: TermId) -> bool {
    g == REQUEST.get() && current() == Some(term) && desk(|_| ()).is_some()
}
fn error(msg: &str) {
    desk(|d| {
        d.busy = false;
        d.error = Some(msg.into());
        d.notice = None;
    });
    draw();
}
fn failure(term: TermId, e: &str) {
    match e {
        "SESSION_EXPIRED" => expired(),
        "ACCESS_REVOKED" => reload(term, false),
        "DOCUMENT_CONFLICT" => error(
            "마감되었거나 다른 담당자가 먼저 변경했습니다. 새로고침 후 확인하세요. 같은 총무부장이 세 번 연속 맡게 되면 다른 총무부장이 등록해야 합니다.",
        ),
        "INVALID_DOCUMENT" => error(
            "거래일과 임기, 입출금 방향, 금액을 다시 확인하세요. 다른 달에 연결된 전표는 새로고침으로 확인할 수 있습니다.",
        ),
        _ => error(
            "서버에서 처리 결과를 받지 못했습니다. 같은 내용으로 다시 시도하거나 새로고침하세요.",
        ),
    }
}
fn load(term: TermId, id: Option<StatementId>, message: Option<&'static str>) {
    let generation = invalidate();
    finance(|l| {
        l.ledger = None;
        l.bank = Some(Desk {
            busy: true,
            ..Desk::default()
        });
    });
    draw();
    spawn_local(async move {
        let res = call(term, json!({"action":"bank"})).await;
        if !valid(generation, term) {
            return;
        }
        let v = match res {
            Ok(v) => v,
            Err(e) => return failure(term, &e),
        };
        let Ok(index) = serde_json::from_value::<Overview>(v) else {
            return error("대조 목록을 읽을 수 없습니다.");
        };
        let mut detail = None;
        let mut notice = message;
        if let Some(id) = id {
            if let Some(month) = index.months.iter().find(|m| m.id == id) {
                let res = call(term, json!({"action":"bank_detail","statement_id":id})).await;
                if !valid(generation, term) {
                    return;
                }
                let v = match res {
                    Ok(v) => v,
                    Err(e) => return failure(term, &e),
                };
                let Ok(item) = serde_json::from_value::<Detail>(v) else {
                    return error("대조 내역을 읽을 수 없습니다.");
                };
                if item.id != id
                    || item.rows.len() != item.links.len()
                    || item.revision != month.revision
                {
                    return error("대조 내역이 변경되었습니다. 새로고침하세요.");
                }
                detail = Some(item);
            } else {
                notice = Some("대조 자료가 교체되었습니다. 최신 내역을 선택하세요.");
            }
        }
        desk(|d| {
            d.overview = Some(index);
            d.detail = detail;
            d.busy = false;
            d.notice = notice;
        });
        draw();
    })
}
fn send(term: TermId, mut job: Value) {
    let Some(key) = reviews::request_key() else {
        return error("요청 번호를 만들 수 없습니다.");
    };
    let Some(()) = desk(|d| {
        if let Some(old) = &d.retry
            && old["action"] == job["action"]
            && old["body"] == job["body"]
            && old["statement_id"] == job["statement_id"]
        {
            job = old.clone();
        } else {
            job["key"] = json!(key);
        }
        d.retry = Some(job.clone());
        d.busy = true;
        d.error = None;
        d.notice = None;
    }) else {
        return;
    };
    let generation = invalidate();
    draw();
    spawn_local(async move {
        let res = call(term, job).await;
        if !valid(generation, term) {
            return;
        }
        match res {
            Ok(v) => {
                if let Ok(id) = serde_json::from_value(v["id"].clone()) {
                    load(
                        term,
                        Some(id),
                        Some("대조 결과를 저장했습니다. 월별 요약에 반영되었습니다."),
                    )
                } else {
                    error("저장 결과를 확인하지 못했습니다. 월별 결과를 확인하세요.")
                }
            }
            Err(e) => failure(term, &e),
        }
    })
}
fn update(term: TermId, action: Action) {
    if let Some(job)=desk(|d|{
        let p=d.detail.as_ref().filter(|p|p.edit)?;
        Some(json!({"action":"match_bank","statement_id":p.id,"body":{"revision":p.revision,"action":action}}))
    }).flatten(){send(term,job)}
}
fn select_file(term: TermId) {
    let Some(file) = input("bk-file").files().and_then(|l| l.get(0)) else {
        return;
    };
    if file.size() > import::LIMIT as f64 {
        return error("5MB 이하 파일을 선택하세요.");
    }
    let generation = invalidate();
    desk(|d| {
        d.busy = true;
        d.error = None;
    });
    draw();
    spawn_local(async move {
        let data = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        if !valid(generation, term) {
            return;
        }
        let Ok(raw) = data else {
            return error("파일을 다시 선택하세요.");
        };
        let grid = match import::read(&file.name(), &js_sys::Uint8Array::new(&raw).to_vec()) {
            Ok(g) => g,
            Err(e) => return error(e),
        };
        let columns = import::guess(&grid);
        desk(|d| {
            d.busy = false;
            d.file = Some(Preview {
                grid,
                columns,
                bank: String::new(),
                ready: None,
            });
        });
        draw();
        focus("bk-name");
    })
}
fn apply_preset() {
    let name = input("bk-name").value().trim().to_string();
    let Some(columns) = desk(|d| {
        d.overview
            .as_ref()?
            .presets
            .iter()
            .find(|p| p.bank == name)
            .map(|p| p.columns.clone())
    })
    .flatten() else {
        return label(
            "bk-preset",
            "열 지정을 확인하면 이번 은행의 설정으로 저장됩니다.",
        );
    };
    input("bk-first").set_value(&(columns.skip + 1).to_string());
    for (i, n) in columns.fields.iter().enumerate() {
        by(&format!("bk-col-{i}"))
            .unchecked_into::<HtmlSelectElement>()
            .set_value(&n.to_string());
    }
    label(
        "bk-preset",
        "저장된 열 지정을 적용했습니다. 파일의 열 순서를 확인하세요.",
    )
}
fn validate() {
    let name = input("bk-name").value().trim().to_string();
    let Some(skip) = input("bk-first")
        .value()
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&n| n <= 100)
    else {
        return notice("bk-error", "첫 거래 행을 1~101 사이로 입력하세요.");
    };
    let fields = std::array::from_fn(|i| {
        by(&format!("bk-col-{i}"))
            .unchecked_into::<HtmlSelectElement>()
            .value()
            .parse()
            .unwrap_or(usize::MAX)
    });
    let Some(result) = desk(|d| {
        let file = d.file.as_mut()?;
        file.bank = name.clone();
        file.columns = Columns { fields, skip };
        let statement = match import::map(&file.grid, name, file.columns.clone()) {
            Ok(s) => s,
            Err(e) => return Some(Err(e)),
        };
        if d.overview
            .as_ref()
            .is_some_and(|p| statement.rows.iter().any(|r| r.date > p.today))
        {
            return Some(Err("미래 날짜가 포함되어 있습니다.".into()));
        }
        if d.previous(&statement).is_some_and(|m| m.closed) {
            return Some(Err("이미 마감된 달입니다.".into()));
        }
        if let Some(file) = d.file.as_mut() {
            file.ready = Some(statement);
        }
        d.error = None;
        Some(Ok(()))
    })
    .flatten() else {
        return;
    };
    match result {
        Ok(()) => {
            draw();
            focus("bk-import")
        }
        Err(e) => notice("bk-error", &e),
    }
}
fn redraw_selected() {
    let offsets = ["content", "bk-left", "bk-right"].map(|id| by(id).scroll_top());
    draw();
    for (i, id) in ["content", "bk-left", "bk-right"].iter().enumerate() {
        by(id).set_scroll_top(offsets[i]);
    }
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(doc, "change", |e| {
        if let Some(el) = target(&e)
            && el.id() == "bk-file"
            && let Some(term) = current()
        {
            select_file(term)
        }
    });
    listen(doc, "input", |e| {
        let Some(el) = target(&e) else { return };
        let id = el.id();
        if id == "bk-name" || id == "bk-first" || id.starts_with("bk-col-") {
            if id == "bk-name" {
                apply_preset()
            }
            notice("bk-error", "");
            if desk(|d| d.file.as_mut().and_then(|f| f.ready.take()).is_some()) == Some(true) {
                // Editing a validated mapping invalidates its submit button.
                let _ = by("bk-import").set_attribute("disabled", "");
                label("bk-edit", "변경한 열 확인");
                visible("bk-import", false);
                if let Some(el) = document().query_selector("#bk .bk-check").ok().flatten() {
                    el.remove();
                }
            }
        }
    })
}
pub(super) fn handle(id: &str) -> bool {
    let Some(op) = id.strip_prefix("bk-") else {
        return false;
    };
    let Some(term) = current() else { return false };
    if desk(|d| d.busy) == Some(true) {
        return true;
    }
    if let Some(id) = op.strip_prefix("detail-").and_then(|s| s.parse().ok()) {
        load(term, Some(id), None)
    } else if let Some(n) = op.strip_prefix("row-").and_then(|n| n.parse().ok()) {
        desk(|d| d.row = (d.row != Some(n)).then_some(n));
        redraw_selected()
    } else if let Some(p) = op.strip_prefix("post-").and_then(|s| s.parse().ok()) {
        desk(|d| d.entry = (d.entry != Some(p)).then_some(p));
        redraw_selected()
    } else if let Some(row) = op.strip_prefix("undo-").and_then(|s| s.parse().ok()) {
        update(term, Action::Undo { row })
    } else {
        match op{
            "open"=>load(term,None,None),
            "refresh"=>load(term,desk(|d|d.detail.as_ref().map(|p|p.id)).flatten(),None),
            "back"=>{
                if desk(|d|d.file.is_some() || d.detail.is_some())==Some(true){load(term,None,None)}
                else{finance(|l|l.bank=None);budgets::load(false)}
            }
            "pick"=>input("bk-file").click(),
            "validate"=>validate(),
            "edit"=>{
                if desk(|d|d.file.as_mut().and_then(|f|f.ready.take()).is_some())==Some(true){draw()}else{validate()}
            }
            "import"=>if let Some(job)=desk(|d|{
                let s=d.file.as_ref()?.ready.as_ref()?;
                let old=d.previous(s);
                Some(json!({"action":"import_bank","body":{"statement":s,"replace":old.map(|m|m.id),"revision":old.map(|m|m.revision)}}))
            }).flatten(){send(term,job)},
            "auto"=>update(term,Action::Auto),
            "pair"=>if let Some((Some(row),Some(entry)))=desk(|d|(d.row,d.entry)){update(term,Action::Pair{row,entry})},
            "missing"=>if let Some(Some(n))=desk(|d|d.row){
                popup("장부에 없는 거래",format!(r#"<div class="expense"><p>통장 {}행을 장부에서 찾을 수 없는 이유를 남겨 주세요. 사유를 기록해도 잔액 차이는 그대로 유지됩니다.</p>
                    <label>사유<input id="bk-reason" maxlength="300" placeholder="예시) 이자 입금 전표 작성 예정"></label>
                    <p id="bk-warning" role="alert" hidden></p><footer><button class="primary" id="bk-confirm">사유 저장</button></footer></div>"#,n+1));
                focus("bk-reason")
            },
            "confirm"=>if let Some(Some(row))=desk(|d|d.row){
                let reason=input("bk-reason").value().trim().to_string();
                if reason.is_empty(){notice("bk-warning","사유를 입력하세요.")}
                else{dialog().close();update(term,Action::Missing{row,reason})}
            },
            _=>{}
        }
    }
    true
}

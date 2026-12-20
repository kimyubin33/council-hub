use super::ledger::{call, current, finance, save_file};
use super::*;
use crate::closing::{Desk, Index, Report};
use core_types::DocumentId;

fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    finance(|l| l.closing.as_mut().map(f)).flatten()
}
fn draw() {
    change(true, |v| v.panel = false)
}
fn error(s: &str) {
    desk(|d| {
        d.busy = false;
        d.error = Some(s.into())
    });
    draw()
}
fn month() -> Option<String> {
    desk(|d| Some(d.index.as_ref()?.checks.month.clone())).flatten()
}
fn load(term: TermId, selected: Option<String>, archive: Option<DocumentId>) {
    finance(|l| {
        l.ledger = None;
        l.bank = None;
        l.closing = Some(Desk::default());
    });
    run(
        term,
        json!({"action":"closings","month":selected}),
        move |v| {
            let Ok(idx) = serde_json::from_value::<Index>(v) else {
                return error("마감 기록을 읽을 수 없습니다.");
            };
            let found = archive.and_then(|id| idx.history.iter().find(|a| a.id == id));
            if let Some(a) = found
                && idx.checks.month != a.month
            {
                return load(term, Some(a.month.clone()), archive);
            }
            let missing = archive.is_some() && found.is_none();
            desk(|d| {
                d.index = Some(idx);
            });
            if missing {
                error("이 임기에서 보존용 묶음을 찾지 못했습니다.")
            } else {
                draw();
                if let Some(id) = archive {
                    download_archive(term, id)
                }
            }
        },
    );
}
pub(super) fn open_archive(id: DocumentId) {
    change(true, |v| v.navigate(4));
    if let Some(term) = current() {
        load(term, None, Some(id))
    }
}
fn run(term: TermId, job: Value, done: impl FnOnce(Value) + 'static) {
    let generation = invalidate();
    desk(|d| {
        d.busy = true;
        d.error = None;
    });
    draw();
    spawn_local(async move {
        let res = call(term, job).await;
        if generation != REQUEST.get()
            || current() != Some(term)
            || desk(|d| d.busy = false).is_none()
        {
            return;
        }
        match res {
            Ok(v) => done(v),
            Err(e) => match e.as_str() {
                "SESSION_EXPIRED" => expired(),
                "ACCESS_REVOKED" => reload(term, false),
                "DOCUMENT_CONFLICT" => error(
                    "장부나 통장 대조, 결재 상태가 변경되었습니다. 새로고침해 점검표를 다시 확인하세요.",
                ),
                "INVALID_DOCUMENT" => {
                    error("임기 안의 기간을 선택하고 시작일과 종료일을 확인하세요.")
                }
                _ => error(
                    "처리 결과를 받지 못했습니다. 같은 내용으로 다시 시도하거나 새로고침하세요.",
                ),
            },
        }
    });
}
fn confirm() {
    let Some((month, advances)) = desk(|d| {
        let i = d.index.as_ref()?;
        i.ready()
            .then(|| (i.checks.month.clone(), i.checks.advances))
    })
    .flatten() else {
        return;
    };
    if input("cl-month").value() != month {
        return error("월 조회를 눌러 선택한 월의 점검표를 먼저 확인하세요.");
    }
    let reason = if advances > 0 {
        let text = input("cl-reason").value().trim().to_string();
        if text.is_empty() {
            return error("미정산 선지급 사유를 입력하세요.");
        }
        text
    } else {
        String::new()
    };
    desk(|d| d.reason = reason);
    popup(
        "월 마감 요청",
        format!(
            r#"<div class="expense"><p>{} 장부를 공동 결재에 올립니다. 두 사람이 승인하면 해당 월의 전표와 통장 대조가 잠기며 보존용 묶음이 생성됩니다.</p>
        <p>빠진 거래와 증빙이 없는지 확인하세요. 마감 후 정정은 열린 달에서만 가능합니다.</p><footer><button class="primary" id="cl-confirm">공동 결재 요청</button></footer></div>"#,
            crate::view::plain(&month)
        ),
    );
}
fn send(term: TermId) {
    dialog().close();
    let Some(key) = reviews::request_key() else {
        return error("요청 번호를 만들 수 없습니다.");
    };
    let Some((job, month)) = desk(|d| {
        let idx = d.index.as_ref()?;
        if !idx.ready() {
            return None;
        }
        let month = &idx.checks.month;
        let body = json!({"month":month,"reason":(!d.reason.is_empty()).then_some(&d.reason)});
        let job = d
            .retry
            .as_ref()
            .filter(|r| r["body"] == body)
            .cloned()
            .unwrap_or_else(|| json!({"action":"close_month","body":body,"key":key}));
        d.retry = Some(job.clone());
        Some((job, month.clone()))
    })
    .flatten() else {
        return;
    };
    run(term, job, move |_| load(term, Some(month), None))
}
fn save(data: Value, mime: &str, name: &str) {
    let Some(bytes) = data["data"]
        .as_str()
        .and_then(|s| data_encoding::BASE64.decode(s.as_bytes()).ok())
    else {
        return error("파일을 읽지 못했습니다.");
    };
    match save_file(&bytes, mime, name) {
        Ok(()) => draw(),
        Err(e) => error(e),
    }
}
fn download_archive(term: TermId, id: DocumentId) {
    let Some(month) = desk(|d| {
        let idx = d.index.as_ref()?;
        if !idx.can_download {
            return None;
        }
        idx.history
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.month.clone())
    })
    .flatten() else {
        return error("보존용 묶음을 내려받을 수 없습니다.");
    };
    run(term, json!({"action":"archive","id":id}), move |v| {
        save(v, "application/zip", &format!("학생회_보존용_{month}.zip"))
    })
}
fn settlement(term: TermId, op: &str) {
    let (from, to) = (input("cl-from").value(), input("cl-to").value());
    if from.is_empty() || to.is_empty() || from > to {
        return error("시작일과 종료일을 확인하세요.");
    }
    let file = match op {
        "preview" => {
            desk(|d| {
                d.period = Some((from.clone(), to.clone()));
                d.report = None;
            });
            None
        }
        "pdf" => Some(("결산서", "pdf", "application/pdf")),
        "xlsx" => Some((
            "결산서",
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )),
        "public" => Some(("공개용_결산_요약", "pdf", "application/pdf")),
        _ => return,
    };
    if file.is_some()
        && desk(|d| {
            d.report
                .as_ref()
                .is_some_and(|r| r.from == from && r.to == to)
        }) != Some(true)
    {
        desk(|d| {
            d.period = Some((from, to));
            d.report = None;
        });
        return error("기간을 변경했습니다. 다시 미리보기를 누르세요.");
    }
    let format = if file.is_none() { "json" } else { op };
    run(
        term,
        json!({"action":"settlement","range":{"from":from,"to":to,"format":format}}),
        move |v| {
            if let Some((name, ext, mime)) = file {
                return save(v, mime, &format!("학생회_{name}_{from}_{to}.{ext}"));
            }
            let Ok(r) = serde_json::from_value::<Report>(v) else {
                return error("결산서를 읽지 못했습니다.");
            };
            if r.from != from || r.to != to {
                return error("요청한 기간과 결산서의 기간이 다릅니다.");
            }
            desk(|d| d.report = Some(r));
            draw()
        },
    );
}
pub(super) fn handle(id: &str) -> bool {
    let Some(op) = id.strip_prefix("cl-") else {
        return false;
    };
    let Some(term) = current() else { return false };
    if desk(|d| d.busy) == Some(true) {
        return true;
    }
    match op {
        "open" => load(term, None, None),
        "back" => {
            finance(|l| l.closing = None);
            budgets::load(false)
        }
        "bank" => {
            finance(|l| l.closing = None);
            bank::handle("bk-open");
        }
        "refresh" if desk(|d| d.period.is_some()) == Some(true) => settlement(term, "preview"),
        "refresh" | "list" => load(term, month(), None),
        "check" => {
            let m = input("cl-month").value();
            if m.is_empty() {
                error("조회할 월을 선택하세요.")
            } else {
                load(term, Some(m), None)
            }
        }
        "request" => confirm(),
        "confirm" => send(term),
        "report" => {
            desk(|d| {
                d.period = d.index.as_ref().and_then(Index::period);
                d.report = None;
                d.error = None;
            });
            draw()
        }
        "preview" | "pdf" | "xlsx" | "public" => settlement(term, op),
        _ => {
            if let Some(id) = op.strip_prefix("zip-").and_then(|s| s.parse().ok()) {
                download_archive(term, id)
            }
        }
    }
    true
}

use super::*;
use crate::view::plain;

thread_local! {
    static LIST:RefCell<Value>=const{RefCell::new(Value::Null)};
}

pub(super) fn clear() {
    LIST.set(Value::Null);
}
pub(super) fn inbox(note: &str) {
    let Some(term) = term() else {
        return;
    };
    let seq = next();
    clear();
    popup("가입 신청",r#"<div class="hb-dialog"><p id="hb-note">신청을 확인하고 있습니다…</p><button id="hb-join-list">새로고침</button></div>"#.into());
    let note = plain(note);
    spawn_local(async move {
        let result = call(term, json!({"action":"join_inbox"})).await;
        if !active_dialog(seq) {
            return;
        }
        let data = match result {
            Ok(d) => d,
            Err(s) => return error(&s),
        };
        let requests = rows(&data["requests"]);
        let acting = data["acting"] == true;
        let pending = requests.iter().filter(|r| r["state"] == "pending").count();
        let mut html = format!(
            r#"<div class="hb-dialog"><div class="row"><b>승인 대기 {pending}건</b><button id="hb-join-list">새로고침</button></div><p id="hb-note" role="status">{note}</p>"#
        );
        if acting {
            html += "<p>결재 대행 기간에는 가입 신청을 처리할 수 없습니다.</p>";
        }
        if pending == 0 {
            html += "<p>대기 중인 신청이 없습니다.</p>";
        }
        let mut history = String::new();
        for (i, r) in requests.iter().enumerate() {
            let who = format!("{} · {}장", esc(&r["name"]), esc(&r["department"]));
            if r["state"] == "pending" {
                html += &format!(
                    r#"<div class="join-row"><div><strong>{who}</strong><p>{}</p><small>신청 {} · 한국 시간</small></div><button id="hb-join-open-{i}" {}>검토하기</button></div>"#,
                    esc(&r["email"]),
                    esc(&r["submitted"]),
                    if acting { "disabled" } else { "" }
                );
            } else {
                let result = match raw(&r["state"]) {
                    "approved" => "승인",
                    "rejected" => "반려",
                    "expired" => "만료",
                    _ => "신청 취소",
                };
                let reviewer = if r["reviewer"].is_string() {
                    let title = if r["reviewer_role"] == "PRESIDENT" {
                        "학회장"
                    } else {
                        "부학회장"
                    };
                    format!(" · {title} {}", esc(&r["reviewer"]))
                } else {
                    String::new()
                };
                let reason = if r["state"] == "rejected" {
                    team::reason(raw(&r["reason"]))
                } else {
                    ""
                };
                history += &format!(
                    r#"<div class="join-row"><div>{who}<p>{result}{reviewer}</p><small>{reason}</small></div><small>신청 {}</small></div>"#,
                    esc(&r["submitted"])
                );
            }
        }
        if !history.is_empty() {
            html += "<h3>처리 내역</h3>";
            html += &history;
        }
        html += r#"<button id="hb-personal">내 설정</button></div>"#;
        LIST.set(data);
        popup("가입 신청", html);
    })
}

fn item(index: usize) -> Option<Value> {
    LIST.with_borrow(|d| {
        let r = d["requests"].get(index)?;
        (r["state"] == "pending" && d["acting"] == false).then(|| r.clone())
    })
}
fn open(i: usize) {
    let Some(r) = item(i) else {
        return;
    };
    next();
    let extra = if r["role"] == "TREASURER" {
        "총무부장은 본인의 인증 앱 등록 후 업무실을 이용할 수 있습니다."
    } else {
        ""
    };
    let mut reasons = String::new();
    for key in ["roster", "department", "capacity", "duplicate"] {
        reasons += &format!(r#"<option value="{key}">{}</option>"#, team::reason(key));
    }
    popup(
        "가입 신청 검토",
        format!(
            r#"<div class="hb-dialog"><h2>{} · {}장</h2><p>{}</p><small>신청 {} · 한국 시간</small>
        <p>공식 명단과 이름, 이메일, 부서를 대조하세요. 한 명이 승인하면 바로 가입이 확정됩니다. {extra}</p>
        <label><input type="checkbox" id="hb-join-checked"> 공식 명단을 확인했습니다.</label>
        <button class="primary" id="hb-join-yes-{i}">가입 승인</button>
        <h3>반려하기</h3><label for="hb-join-reason">신청자에게 전달할 사유</label>
        <select id="hb-join-reason"><option value="">사유 선택</option>{reasons}</select>
        <p id="hb-note" role="status"></p><button id="hb-join-no-{i}">반려하기</button> <button id="hb-join-list">목록으로</button></div>"#,
            esc(&r["name"]),
            esc(&r["department"]),
            esc(&r["email"]),
            esc(&r["submitted"])
        ),
    );
}
fn decide(i: usize, yes: bool) {
    let (Some(term), Some(r)) = (term(), item(i)) else {
        return;
    };
    if !has("hb-join-checked") {
        return;
    }
    if yes && !input("hb-join-checked").checked() {
        return label("hb-note", "공식 명단을 확인한 뒤 승인하세요.");
    }
    let reason = select("hb-join-reason").value();
    if !yes && reason.is_empty() {
        return label("hb-note", "반려 사유를 선택하세요.");
    }
    let Some(key) = reviews::request_key() else {
        return label("hb-note", "요청을 준비하지 못했습니다.");
    };
    let seq = next();
    let body = json!({"version":r["version"],"action":if yes{"approve"}else{"reject"},"reason":(!yes).then_some(reason)});
    let req = json!({"action":"join_decision","id":r["id"],"key":key,"body":body});
    for id in [format!("hb-join-yes-{i}"), format!("hb-join-no-{i}")] {
        let _ = by(&id).set_attribute("disabled", "");
    }
    label("hb-note", "신청을 처리하고 있습니다…");
    spawn_local(async move {
        let response = call(term, req).await;
        if !active_dialog(seq) {
            return;
        }
        match response {
            Ok(_) => {
                inbox(if yes {
                    "가입을 승인했습니다."
                } else {
                    "가입 신청을 반려했습니다."
                });
                load();
            }
            Err(e) if e == "HUB_CONFLICT" => inbox(
                "이미 처리됐거나 부서 정원 또는 등록 정보가 변경됐습니다. 최신 목록을 확인하세요.",
            ),
            Err(e) => error(&e),
        }
    });
}
pub(super) fn handle(key: &str) {
    if key == "join-list" {
        return inbox("");
    }
    for (prefix, decision) in [
        ("join-open-", None),
        ("join-yes-", Some(true)),
        ("join-no-", Some(false)),
    ] {
        if let Some(i) = key
            .strip_prefix(prefix)
            .and_then(|s| s.parse::<usize>().ok())
        {
            return match decision {
                Some(yes) => decide(i, yes),
                None => open(i),
            };
        }
    }
}

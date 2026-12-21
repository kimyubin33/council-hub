use super::*;
use crate::meeting::{self as view, esc, online, phase, raw, rows};
use wasm_bindgen::closure::Closure;
mod draft;
mod forms;

#[derive(Default)]
struct Desk {
    data: Value,
    selected: Value,
    loading: u64,
    busy: bool,
    vote: Value,
    last_ping: f64,
    op: String,
    pending: Value,
    retry: Option<Value>,
}
thread_local! {static DESK:RefCell<Desk>=RefCell::default();}

pub(super) fn clear() {
    draft::reset();
    DESK.set(Desk::default());
}

fn modal(title: &str, body: String) {
    popup(
        title,
        format!(
            r#"<section class="mt-dialog">{body}<p id="mt-error" role="alert" hidden></p></section>"#
        ),
    );
}
fn error(text: &str) {
    if dialog().open() && exists("mt-error") {
        notice("mt-error", text);
    } else {
        status(text);
    }
}
fn current() -> Value {
    DESK.with_borrow(|d| d.data["meeting"].clone())
}
fn selected() -> Value {
    DESK.with_borrow(|d| d.selected.clone())
}
fn choose(m: Value) {
    DESK.with_borrow_mut(|d| d.selected = m);
}
fn card(m: &Value) -> bool {
    m["phase"] == "live" || m["phase"] == "lobby"
}
fn poll_view(m: &Value, p: &Value) {
    DESK.with_borrow_mut(|d| {
        d.vote = p.clone();
        d.selected = m.clone();
    });
    modal(
        "표결",
        format!(r#"<div id="mt-ballot">{}</div>"#, view::poll(p, m, true)),
    );
}
fn display(s: Scope, data: Value) {
    let m = &data["meeting"];
    let (tools, bar) = view::banner(&data);
    by("mt-tools").set_inner_html(&tools);
    visible("mt-bar", !bar.is_empty());
    by("mt-bar").set_inner_html(&bar);
    if s.write {
        let waiting = m["executive"] == true && m["opinions"]["released"] == false;
        let blocked = m["phase"] == "live" && (m["attending"] != true || waiting);
        visible("ch-composer", !blocked);
        if waiting {
            attr(
                "mt-bar",
                "title",
                "부장 의견이 모이거나 3분이 지나면 작성할 수 있습니다.",
            );
        } else if blocked {
            attr("mt-bar", "title", "참석자만 회의 중에 작성할 수 있습니다.");
        } else {
            attr("mt-bar", "title", "");
        }
    }
    if dialog().open() && m["id"] == selected()["id"] && !m.is_null() {
        if exists("mt-ballot") {
            let id = DESK.with_borrow(|d| d.vote["id"].clone());
            if let Some(p) = rows(&m["polls"]).iter().find(|p| p["id"] == id) {
                DESK.with_borrow_mut(|d| {
                    d.vote = p.clone();
                    d.selected = m.clone();
                });
                by("mt-ballot").set_inner_html(&view::poll(p, m, true));
            }
        } else if exists("mt-op-list") {
            if m["revision"] != selected()["revision"] {
                error("안건이 바뀌었습니다. 창을 닫고 새 안건을 확인하세요.");
            } else {
                choose(m.clone());
                by("mt-op-list").set_inner_html(&opinions(m));
                if !exists("mt-op-text") || m["opinions"]["sent"] == true {
                    by("mt-op-entry").set_inner_html(&opinion_form(m));
                }
            }
        } else if exists("mt-overview") {
            choose(m.clone());
            by("mt-overview").set_inner_html(&overview(m));
        } else if exists("mt-preview") && m["revision"] == selected()["revision"] {
            choose(m.clone());
            by("mt-preview").set_inner_html(&view::minutes(m));
        }
    }
    DESK.with_borrow_mut(|d| d.data = data);
}

pub(super) fn load(s: Scope) {
    let n = DESK.with_borrow_mut(|d| {
        d.loading += 1;
        d.loading
    });
    spawn_local(async move {
        let r = s.call(json!({"action":"meetings"})).await;
        if !s.valid() || !exists("mt-bar") || DESK.with_borrow(|d| d.loading != n) {
            return;
        }
        match r {
            Ok(v) if v["room_id"] == json!(s.room) => display(s, v),
            Err(e) => s.error(&e),
            _ => {}
        }
    });
}

fn open(s: Scope, id: String, vote: Option<String>) {
    spawn_local(async move {
        let r = s.call(json!({"action":"meetings","id":id})).await;
        if !s.valid() {
            return;
        }
        let data = match r {
            Ok(v) => v,
            Err(e) => {
                s.error(&e);
                return;
            }
        };
        let m = &data["meeting"];
        if m["id"] != id {
            return;
        }
        if let Some(id) = vote {
            if let Some(p) = rows(&m["polls"]).iter().find(|p| p["id"] == id) {
                poll_view(m, p);
            }
        } else {
            choose(m.clone());
            if m["phase"] == "done" || m["phase"] == "review" && m["attending"] == true {
                preview(m);
            } else if m["phase"] == "draft" && m["host"] == true {
                forms::edit(m);
            } else {
                info(m);
            }
        }
    });
}

fn post(s: Scope, op: &str, mut body: Value) {
    if DESK.with_borrow(|d| d.busy) {
        return;
    }
    let m = selected();
    let vote = matches!(op, "ballots" | "close" | "decide");
    let mut req = json!({"action":"meeting","op":op});
    if vote {
        req["vote"] = DESK.with_borrow(|d| d.vote["id"].clone());
    } else if op != "create" {
        req["id"] = m["id"].clone();
        body["revision"] = m["revision"].clone();
    }
    req["body"] = body;
    let Some(key) = reviews::request_key() else {
        return;
    };
    let job = DESK.with_borrow_mut(|d| {
        d.busy = true;
        if let Some(last) = &d.retry
            && ["op", "id", "vote", "body"]
                .iter()
                .all(|k| last[*k] == req[*k])
        {
            return last.clone();
        }
        req["key"] = json!(key);
        d.retry = Some(req.clone());
        req
    });
    let operation = op.to_owned();
    let was_modal = dialog().open();
    if was_modal {
        error("처리 중…");
    }
    spawn_local(async move {
        let r = s.call(job).await;
        if !s.valid() {
            return;
        }
        DESK.with_borrow_mut(|d| d.busy = false);
        match r {
            Ok(_) => {
                DESK.with_borrow_mut(|d| d.retry = None);
                if was_modal && exists("mt-error") {
                    dialog().close();
                }
                status(match operation.as_str() {
                    "minutes" => {
                        "회의록을 게시했습니다. 참석자 전원이 확인하면 공식 기록에 등록됩니다."
                    }
                    "ballots" => "투표가 완료됐습니다. 마감 후 결과를 확인하세요.",
                    "confirm" => "회의록을 확인했습니다.",
                    _ => "",
                });
                refresh();
            }
            Err(e) if e == "SESSION_EXPIRED" => expired(),
            Err(e) => {
                error(match e.as_str() {
                    "ACCESS_REVOKED" => "현재 권한으로 진행할 수 없습니다.",
                    "CHAT_INVALID" => "안건, 선택지, 참석자 또는 날짜를 확인하세요.",
                    "CHAT_CONFLICT" => {
                        "참석 인원, 표결 마감 또는 문서 버전이 바뀌었습니다. 창을 닫고 최신 내용을 확인하세요."
                    }
                    _ => "처리 결과를 확인하지 못했습니다. 연결 후 다시 시도하세요.",
                });
                load(s);
            }
        }
    });
}

fn confirm(op: &str, title: &str, message: &str, label: &str, body: Value) {
    DESK.with_borrow_mut(|d| {
        d.op = op.into();
        d.pending = body;
    });
    modal(
        title,
        format!(
            r#"<p>{}</p><div class="mt-actions"><button id="mt-dismiss">취소</button><button class="primary" id="mt-accept">{}</button></div>"#,
            plain(message),
            plain(label)
        ),
    );
}

fn opinions(m: &Value) -> String {
    let o = &m["opinions"];
    let mut body = if o["released"] == true {
        "<p>학회장단도 의견을 남길 수 있습니다.</p>".to_owned()
    } else {
        format!(
            "<p>부장 {}명의 의견을 기다리고 있습니다. 모두 작성하거나 3분이 지나면 학회장단도 발언할 수 있습니다.</p>",
            o["waiting"]
        )
    };
    for p in rows(&o["entries"]) {
        body += &format!(
            r#"<section class="mt-note"><b>{}</b><p>{}</p></section>"#,
            esc(&p["name"]),
            esc(&p["text"])
        );
    }
    body
}
fn opinion_form(m: &Value) -> String {
    if m["opinions"]["sent"] == true
        || m["attending"] != true
        || m["joined"] != true
        || (m["opinions"]["released"] != true && m["executive"] == true)
    {
        return String::new();
    }
    r#"<label>내 의견 · 안건당 한 번<textarea id="mt-op-text" rows="3" maxlength="500"></textarea></label><footer><button class="primary" id="mt-op-save">의견 남기기</button></footer>"#.into()
}
fn overview(m: &Value) -> String {
    let mut out = format!(
        "<small>{} · 현재 접속 {}명</small><h3>{}</h3>",
        phase(m),
        online(m),
        esc(&m["title"])
    );
    if !m["regular_on"].is_null() {
        let role = if m["phase"] == "lobby" {
            "진행 예정"
        } else {
            "진행"
        };
        out += &format!(
            "<p>정기 회의 {} · {role} {}</p>",
            esc(&m["regular_on"]),
            esc(&m["facilitator"])
        );
    }
    if !m["rotation_note"].is_null() {
        out += &format!("<p>{}</p>", esc(&m["rotation_note"]));
    }
    out += "<ol>";
    for (i, a) in rows(&m["agenda"]).iter().enumerate() {
        out += &format!("<li>{}", esc(a));
        if let Some(b) = rows(&m["briefing"]).get(i) {
            out += &format!("<p>{}</p>", esc(b));
        }
        out += "</li>";
    }
    out += "</ol><div class=\"mt-seats\">";
    for p in rows(&m["members"]) {
        let state = if p["online"] == true && card(m) {
            "접속"
        } else if p["attended"] == true {
            "참석"
        } else {
            "미참석"
        };
        out += &format!("<span>{}<small>{state}</small></span>", esc(&p["name"]));
    }
    out += "</div>";
    if m["phase"] == "lobby" {
        if m["late"] == true {
            let count = rows(&m["members"])
                .iter()
                .filter(|p| p["consent"] == true && p["online"] == true)
                .count();
            out += &format!(
                "<p>등록 후 24시간이 지나지 않은 안건입니다. 참석자 과반의 상정 동의가 필요합니다. 현재 동의 {count}명입니다.</p>"
            );
            if m["invited"] == true {
                out += r#"<button id="mt-consent">참석 및 상정 동의</button> "#;
            }
        }
        if m["invited"] == true && m["joined"] == false {
            out += r#"<button id="mt-attend">참석만 하기</button> "#;
        }
        if m["host"] == true {
            out += r#"<button id="mt-cancel">소집 취소</button>"#;
        }
    } else if m["phase"] == "live" && m["attending"] != true {
        out += "<p>개회 당시 참석자만 이 회의에서 발언하고 투표할 수 있습니다.</p>";
    }
    for p in rows(&m["polls"]) {
        out += &view::poll(p, m, false);
    }
    out
}
fn info(m: &Value) {
    modal(
        "안건과 참석자",
        format!(r#"<div id="mt-overview">{}</div>"#, overview(m)),
    );
}
fn preview(m: &Value) {
    modal(
        "회의록 확인",
        format!(r#"<div id="mt-preview">{}</div>"#, view::minutes(m)),
    );
}
fn history() {
    let mut out = String::new();
    DESK.with_borrow(|d| {
        for m in rows(&d.data["recent"]) {
            out += &format!(
                r#"<button class="mt-row" id="mt-open-{}"><b>{}</b><small>{}</small></button>"#,
                esc(&m["id"]),
                esc(&m["title"]),
                phase(m)
            );
        }
    });
    modal("회의 목록", out);
}

pub(super) fn handle(s: Scope, id: &str) {
    if DESK.with_borrow(|d| d.busy) {
        return;
    }
    if !dialog().open() {
        choose(current());
    }
    let m = selected();
    match id {
        _ if id.starts_with("mt-ai-") => draft::handle(s, &m, id),
        "mt-dismiss" => dialog().close(),
        "mt-create" => forms::create(s),
        "mt-submit" => forms::submit(s),
        "mt-history" => history(),
        "mt-info" => info(&m),
        "mt-collect" => post(s, "collect", json!({})),
        "mt-opinions" => {
            let i = m["position"].as_u64().unwrap_or(1) as usize - 1;
            modal(
                "안건별 의견",
                format!(
                    r#"<h3>{}</h3><div id="mt-op-list">{}</div><div id="mt-op-entry">{}</div>"#,
                    esc(&m["agenda"][i]),
                    opinions(&m),
                    opinion_form(&m)
                ),
            );
        }
        "mt-op-save" => {
            let text = area("mt-op-text").value();
            if text.trim().is_empty() {
                error("의견을 입력하세요.");
            } else {
                post(s, "opinions", json!({"text":text}));
            }
        }
        "mt-join" if m["phase"] == "live" => post(s, "join", json!({})),
        "mt-join" => info(&m),
        "mt-consent" | "mt-attend" => post(s, "join", json!({"consent":id=="mt-consent"})),
        "mt-start" => post(s, "start", json!({})),
        "mt-cancel" => confirm(
            "cancel",
            "소집을 취소할까요?",
            "대기 중인 회의가 취소됩니다.",
            "소집 취소",
            json!({}),
        ),
        "mt-next" => post(s, "next", json!({})),
        "mt-end" => confirm(
            "end",
            "회의를 종료할까요?",
            "회의 메시지의 정정을 마치고 안건별 회의록을 작성합니다.",
            "회의 종료",
            json!({}),
        ),
        "mt-new-vote" => forms::vote(&m),
        "mt-launch" => forms::launch(s, &m),
        "mt-results" => {
            if let Some(p) = rows(&m["polls"]).last() {
                poll_view(&m, p);
            }
        }
        "mt-close" => post(s, "close", json!({})),
        "mt-accept" => {
            let (op, body) = DESK.with_borrow(|d| (d.op.clone(), d.pending.clone()));
            post(s, &op, body);
        }
        "mt-edit" | "mt-revise" => forms::edit(&m),
        "mt-add-task" => forms::add_task(&m),
        "mt-post" => forms::publish(s, &m),
        "mt-review" => preview(&m),
        "mt-confirm" => post(s, "confirm", json!({})),
        "mt-record" => {
            if let Ok(id) = raw(&m["record_id"]).parse() {
                navigate_then(7, None, Some(Read::Record { id }));
            }
        }
        _ if id.starts_with("mt-poll-") => {
            if let Some(meeting) = by(id).get_attribute("data-id") {
                open(s, meeting, by(id).get_attribute("data-poll"));
            }
        }
        _ if id.starts_with("mt-open-") => open(s, id[8..].into(), None),
        _ if id.starts_with("mt-drop-") => visible(&format!("mt-task-{}", &id[8..]), false),
        _ if id.starts_with("mt-choice-") || id.starts_with("mt-decide-") => {
            if let Some(i) = id.rsplit('-').next().and_then(|s| s.parse::<usize>().ok()) {
                let opt = DESK.with_borrow(|d| raw(&d.vote["options"][i]).to_string());
                let deciding = id.starts_with("mt-decide");
                confirm(
                    if deciding { "decide" } else { "ballots" },
                    if deciding {
                        "학회장 결정"
                    } else {
                        "투표 확인"
                    },
                    &format!("‘{opt}’ 선택을 확정하면 변경할 수 없습니다."),
                    if deciding {
                        "결정 확정"
                    } else {
                        "투표하기"
                    },
                    json!({"choice":i}),
                );
            }
        }
        _ => {}
    }
}

pub(super) fn bind() {
    listen(&dialog(), "close", |_| {
        if !dialog().open() {
            draft::reset();
        }
    });
    let tick = Closure::wrap(Box::new(|| {
        let Some(s) = scope() else {
            return;
        };
        let m = current();
        if !card(&m) {
            return;
        }
        let now = js_sys::Date::now();
        let poll_due = rows(&m["polls"]).iter().any(|p| {
            p["closed"] == false && p["deadline"].as_f64().is_some_and(|sec| sec * 1000. <= now)
        });
        let ping = DESK.with_borrow_mut(|d| {
            if now - d.last_ping < 25000. {
                return false;
            }
            d.last_ping = now;
            true
        });
        let release = m["opinions"]["released"] == false
            && m["opinions"]["release_at"]
                .as_f64()
                .is_some_and(|sec| sec * 1000. <= now);
        if poll_due || ping || release {
            load(s);
        }
        if ping
            && m["joined"] == true
            && s.write
            && let Some(key) = reviews::request_key()
        {
            spawn_local(async move {
                let r=s.call(json!({"action":"meeting","op":"presence","id":m["id"],"key":key,"body":{}})).await;
                if s.valid() && r.is_err() {
                    load(s);
                }
            });
        }
    }) as Box<dyn FnMut()>);
    let _ = window().set_interval_with_callback_and_timeout_and_arguments_0(
        tick.as_ref().unchecked_ref(),
        1500,
    );
    tick.forget();
}

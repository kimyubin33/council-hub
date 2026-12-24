use super::*;
use crate::{
    hub as ui,
    meeting::{esc, raw, rows},
};
use web_sys::HtmlSelectElement;
mod admissions;
pub(super) mod council;
mod settings;
mod weekly;
mod work;
thread_local! {
    static EPOCH: Cell<u64>=const{Cell::new(0)};
    static HOME: Cell<u64>=const{Cell::new(0)};
    static DIALOG: Cell<u64>=const{Cell::new(0)};
    static HITS: RefCell<Vec<Value>>=const{RefCell::new(Vec::new())};
    static CURSOR: Cell<Option<usize>>=const{Cell::new(None)};
    static ASSIGN: RefCell<Value>=const{RefCell::new(Value::Null)};
    static RETRY: RefCell<Value>=const{RefCell::new(Value::Null)};
}
pub(super) fn next() -> u64 {
    let n = DIALOG.get().wrapping_add(1);
    DIALOG.set(n);
    n
}
pub(super) fn reset() {
    rules::clear();
    EPOCH.set(EPOCH.get().wrapping_add(1));
    next();
    HITS.set(vec![]);
    ASSIGN.set(Value::Null);
    RETRY.set(Value::Null);
    settings::clear();
}
pub(super) fn close() {
    if !dialog().open() && has("hb-google-cancel") && !by("hb-google-cancel").hidden() {
        cancel_google();
    }
    if !dialog().open()
        && (has("query")
            || has("hb-note")
            || document()
                .query_selector("#dialog-body .hb-dialog")
                .ok()
                .flatten()
                .is_some())
    {
        next();
        rules::clear();
        HITS.set(vec![]);
        CURSOR.set(None);
        ASSIGN.set(Value::Null);
        settings::clear();
        label("dialog-body", "");
    }
}
pub(super) fn start_search() {
    next();
    HITS.set(vec![]);
    CURSOR.set(None);
}
pub(super) fn term() -> Option<TermId> {
    VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.term_id))
}
fn has(id: &str) -> bool {
    document().get_element_by_id(id).is_some()
}
fn select(id: &str) -> HtmlSelectElement {
    by(id).unchecked_into()
}
async fn call(t: TermId, r: Value) -> Result<Value, String> {
    api::call("hub", json!({"termId":t,"request":r})).await
}
pub(super) fn active_dialog(n: u64) -> bool {
    DIALOG.get() == n && dialog().open()
}
pub(super) fn error(s: &str) {
    let msg = match s {
        "OFFLINE_MISS" => "이 기기에서 열어 본 내역이 없습니다. 연결 후 다시 확인하세요.",
        "OFFLINE_ONLY" => "서버에 연결한 뒤 사용할 수 있습니다.",
        "SESSION_EXPIRED" | "ACCESS_REVOKED" => {
            expired();
            return;
        }
        "HUB_CONFLICT" => "다른 기기에서 변경되었거나 대상이 없습니다. 목록을 새로고침하세요.",
        "SECURITY_FAILED" => "현재 비밀번호와 새 인증 코드를 확인하세요.",
        "JOIN_DENIED" => "현재 임원의 직책과 2단계 인증, 결재 대행 상태를 확인하세요.",
        "HUB_INVALID" => "입력한 값과 선택 항목을 확인하세요.",
        _ => "서버 응답을 받지 못했습니다. 연결을 확인한 뒤 다시 시도하세요.",
    };
    if dialog().open() && has("hb-note") {
        label("hb-note", msg)
    } else {
        notice("warning", msg)
    }
}
pub(super) fn load() {
    let Some(t) = term() else {
        return;
    };
    let n = HOME.get().wrapping_add(1);
    HOME.set(n);
    let epoch = EPOCH.get();
    spawn_local(async move {
        let response = call(t, json!({"action":"home"})).await;
        if epoch != EPOCH.get() || n != HOME.get() {
            return;
        }
        let mut data = match response {
            Ok(v) => v,
            Err(e) => {
                if matches!(e.as_str(), "SESSION_EXPIRED" | "ACCESS_REVOKED") {
                    error(&e);
                    return;
                }
                json!({"error":true})
            }
        };
        let notices = data["notices"].clone();
        VIEW.with_borrow_mut(|s| {
            if let Some(v) = s
                && let Account::Server(a) = &mut v.account
            {
                if v.page == 0 && has("hb-data") && a.hub != data {
                    by("hb-data").set_inner_html(&ui::dashboard(&data));
                }
                if data["error"] == true && a.hub["rules"].is_object() {
                    data["rules"] = a.hub["rules"].clone();
                }
                let changed = v.page == 6 && a.hub["rules"] != data["rules"];
                a.hub = data;
                if changed {
                    let q = if has("ru-q") {
                        input("ru-q").value()
                    } else {
                        String::new()
                    };
                    render(v, true);
                    if has("ru-q") && !q.is_empty() {
                        input("ru-q").set_value(&q);
                        if let Some(a) = v.account.live() {
                            by("ru-body").set_inner_html(&crate::rules::content(
                                &a.hub["rules"],
                                v.sub,
                                &q,
                            ));
                        }
                    }
                }
            }
        });
        if notices.is_array() {
            alerts::work(rows(&notices));
        }
    });
}
pub(super) fn enabled(k: &str) -> bool {
    let minute = (js_sys::Date::now() as i64 / 60000 + 540) % 1440;
    VIEW.with_borrow(|s| {
        s.as_ref().and_then(|v| v.account.live()).is_some_and(|a| {
            let prefs = &a.hub["prefs"];
            !prefs.is_null() && !ui::quiet(prefs, minute) && ui::enabled(prefs, k, minute)
        })
    })
}

fn open_tasks() {
    alerts::close();
    let Some(t) = term() else {
        return;
    };
    let n = next();
    popup(
        "내 할 일",
        r#"<p id="hb-note">할 일을 불러오고 있습니다…</p>"#.into(),
    );
    spawn_local(async move {
        let data = call(t, json!({"action":"tasks"})).await;
        if n != DIALOG.get() || !dialog().open() || !has("hb-note") {
            return;
        }
        match data {
            Ok(v) => {
                popup("내 할 일", ui::tasks(&v));
                ASSIGN.set(v);
            }
            Err(e) => error(&e),
        }
    })
}
fn edit() {
    let today = crate::calendar::date(js_sys::Date::now() as i64 / 1000);
    ASSIGN.with_borrow(|v| {
        popup("할 일 추가", ui::editor(v, &today.to_string()));
        select("hb-owner").set_value(raw(&v["me"]));
    });
    focus("hb-title");
}
fn add() {
    let owner = select("hb-owner").value();
    let backup = has("hb-backup").then(|| select("hb-backup").value());
    let title = input("hb-title").value();
    let due = input("hb-due").value();
    if title.trim().is_empty()
        || due.is_empty()
        || backup.as_ref().is_none_or(|s| s.is_empty() || s == &owner)
    {
        label(
            "hb-note",
            "제목과 기한을 적고 담당자와 다른 부담당자를 선택하세요.",
        );
        return;
    }
    let record = select("hb-record").value();
    save(
        Value::Null,
        json!({"title":title,"owner_id":owner,"backup_id":backup,"due":due,"weight":select("hb-weight").value().parse::<i32>().ok(),"record_id":(!record.is_empty()).then_some(record)}),
    );
}
fn save(id: Value, body: Value) {
    send("save", id, body);
}
pub(super) fn send(action: &'static str, id: Value, body: Value) {
    let Some(t) = term() else {
        return;
    };
    let Some(key) = reviews::request_key() else {
        return;
    };
    let req = RETRY.with_borrow_mut(|v| {
        if v["body"] != body || v["id"] != id || v["action"] != action {
            *v = json!({"action":action,"body":body,"key":key});
            if action == "save" {
                v["id"] = id;
            }
        }
        v.clone()
    });
    let n = next();
    let epoch = EPOCH.get();
    spawn_local(async move {
        let result = call(t, req).await;
        if epoch != EPOCH.get() {
            return;
        }
        if result.is_ok() {
            RETRY.set(Value::Null);
            load();
            if calendar::active() {
                calendar::load();
            }
        }
        if n != DIALOG.get() || !dialog().open() {
            return;
        }
        match result {
            Ok(_) if action == "rule_action" => rules::history(),
            Err(e) if action == "rule_action" && e == "HUB_CONFLICT" => label(
                "hb-note",
                "이미 발의했거나 판이 바뀌었습니다. 대행 기간에는 규율을 바꿀 수 없습니다. 발의·이력을 다시 확인하세요.",
            ),
            Ok(v) if action == "council_action" => council::open_item(v["id"].clone()),
            Ok(_) if matches!(action, "exams" | "weekly") => {
                dialog().close();
                notice("warning", "");
            }
            Ok(_) => open_tasks(),
            Err(e) => error(&e),
        }
    })
}

pub(super) fn search(link: bool) {
    let Some(t) = term() else {
        return;
    };
    let id = if link { "hb-link" } else { "query" };
    let q = input(id).value().trim().to_owned();
    let n = next();
    HITS.set(vec![]);
    CURSOR.set(None);
    if link {
        by("hb-record").set_inner_html(r#"<option value="">연결하지 않음</option>"#);
    }
    if q.is_empty() || q == "@" || q == "#" {
        return;
    }
    if !VIEW.with_borrow(|s| s.as_ref().is_some_and(|v| v.account.allows(7))) {
        return;
    }
    spawn_local(async move {
        let pause = js_sys::Promise::new(&mut |ok, _| {
            let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&ok, 190);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(pause).await;
        let current =
            || DIALOG.get() == n && dialog().open() && has(id) && input(id).value().trim() == q;
        if !current() {
            return;
        }
        let data = call(t, json!({"action":"find","q":q})).await;
        if !current() {
            return;
        }
        let v = match data {
            Ok(v) => v,
            Err(e) => {
                error(&e);
                return;
            }
        };
        let mut items = rows(&v["items"]).to_vec();
        if link {
            let mut html = String::from(r#"<option value="">연결하지 않음</option>"#);
            for r in items.iter().filter(|r| {
                r["kind"] == "record"
                    && (r["record_kind"] == "minutes"
                        || has("hb-add") && r["record_kind"] == "document")
            }) {
                html += &format!(
                    r#"<option value="{}">{} · {}</option>"#,
                    esc(&r["id"]),
                    esc(&r["title"]),
                    esc(&r["department"])
                );
            }
            by("hb-record").set_inner_html(&html);
        } else {
            items.sort_by_key(|r| {
                ["record", "file", "chat", "event", "expense"]
                    .iter()
                    .position(|k| *k == raw(&r["kind"]))
            });
            let html = ui::results(&items) + &by("results").inner_html();
            by("results").set_inner_html(&html);
            HITS.set(items);
        }
    })
}
pub(super) fn keyboard(k: &KeyboardEvent) {
    if !dialog().open() || !has("query") || k.is_composing() {
        return;
    }
    let len = HITS.with_borrow(Vec::len);
    if len == 0 {
        return;
    }
    let i = CURSOR.get();
    let to = match k.key().as_str() {
        "ArrowDown" => i.map_or(0, |i| (i + 1) % len),
        "ArrowUp" => i.map_or(len - 1, |i| (i + len - 1) % len),
        "Enter" => {
            k.prevent_default();
            hit(i.unwrap_or(0));
            return;
        }
        _ => return,
    };
    k.prevent_default();
    if let Some(i) = i {
        class(&format!("hb-hit-{i}"), "hb-active", false);
    }
    CURSOR.set(Some(to));
    let id = format!("hb-hit-{to}");
    class(&id, "hb-active", true);
    by(&id).scroll_into_view_with_bool(false);
}
fn hit(i: usize) {
    let Some(r) = HITS.with_borrow(|a| a.get(i).cloned()) else {
        return;
    };
    open_source(&r);
}
pub(super) fn open_source(r: &Value) {
    let id = raw(&r["id"]);
    match raw(&r["kind"]) {
        "record" => record(id),
        "decision" => council::open_item(r["id"].clone()),
        "event" => calendar::jump(
            None,
            Some((r["id"].clone(), r["start"].as_i64().unwrap_or_default())),
        ),
        "expense" => {
            if let Ok(id) = id.parse() {
                dialog().close();
                receipts::from_calendar(id)
            }
        }
        "file" | "chat" => {
            let room = VIEW.with_borrow(|s| {
                s.as_ref()?
                    .account
                    .live()?
                    .space
                    .rooms
                    .iter()
                    .position(|x| json!(x.id) == r["room_id"])
            });
            if let Some(room) = room {
                if reviews::leaving("page-2") {
                    return;
                }
                dialog().close();
                alerts::close();
                change(true, |v| {
                    v.navigate(2);
                    v.sub = room;
                    v.tab = usize::from(r["kind"] == "file");
                });
                if r["kind"] == "file" {
                    files::found(r["id"].clone());
                } else {
                    chat::found(raw(&r["title"]));
                }
            }
        }
        _ => {}
    }
}
fn record(id: &str) {
    if let Ok(id) = id.parse() {
        navigate_then(7, None, Some(Read::Record { id }));
    }
}
pub(super) fn handle(id: &str) -> bool {
    let Some(key) = id.strip_prefix("hb-") else {
        return false;
    };
    match key {
        _ if key.starts_with("c-") => council::handle(&key[2..]),
        _ if key.starts_with("join-") => admissions::handle(key),
        "tasks" | "new-top" | "cancel" | "side" | "deadline" => open_tasks(),
        _ if key.starts_with("notice-") => {
            if let Ok(i) = key[7..].parse::<usize>()
                && let Some(t) = term()
                && let Some(v) =
                    VIEW.with_borrow(|s| s.as_ref()?.account.live()?.hub["notices"].get(i).cloned())
            {
                let epoch = EPOCH.get();
                let key = v["key"].clone();
                spawn_local(async move {
                    if call(t, json!({"action":"ack","key":key})).await.is_ok()
                        && EPOCH.get() == epoch
                    {
                        load();
                    }
                });
                if let Ok(id) = raw(&v["expense"]).parse() {
                    alerts::close();
                    receipts::from_calendar(id);
                } else if v["kind"] == "join" && !cfg!(feature = "mobile") {
                    alerts::close();
                    admissions::inbox("");
                } else if v["kind"] == "ai" {
                    alerts::close();
                    popup(
                        "클라우드 AI 사용량",
                        format!(
                            r#"<div class="hb-dialog"><h3>{}</h3><p>{}</p><p>한도 변경은 관리자가 요청하고 학회장과 부학회장이 함께 승인합니다.</p></div>"#,
                            esc(&v["title"]),
                            esc(&v["info"])
                        ),
                    );
                } else if v["kind"] == "delegation" {
                    alerts::close();
                    popup(
                        "결재 대행",
                        format!(
                            r#"<div class="hb-dialog"><h3>{}</h3><p>{}</p><button id="hb-delegation-inbox">결재함 열기</button></div>"#,
                            esc(&v["title"]),
                            esc(&v["info"])
                        ),
                    );
                } else if v["kind"] == "rules" {
                    alerts::close();
                    navigate(6, Some(0));
                    rules::history();
                } else if v["kind"] == "council" {
                    alerts::close();
                    if let Some(key) = raw(&v["key"])
                        .splitn(3, '-')
                        .nth(2)
                        .and_then(|v| v.rsplit_once('-'))
                    {
                        council::open_item(json!(key.0));
                    }
                } else if v["kind"] == "deadline" {
                    open_tasks();
                }
            }
        }
        "delegation-inbox" => navigate(1, None),
        "new" => edit(),
        "weekly" | "weekly-calendar" => weekly::open(),
        "save-weekly" | "save-schedule" => weekly::save(key == "save-schedule"),
        "load" => work::detail(),
        "edit-exams" => work::exams(),
        "save-exams" => work::submit_exams(),
        _ if key.starts_with("work-") => work::action(&key[5..], false),
        _ if key.starts_with("confirm-") => work::action(&key[8..], true),
        _ if key.starts_with("rule-") => {
            if let Some(index) = key[5..].split('-').next().and_then(|s| s.parse().ok()) {
                super::rules::article(index);
            }
        }
        "add" => add(),
        "retry" => load(),
        "reviews" => navigate(1, None),
        "mine" => {
            change(true, |v| {
                v.navigate(1);
                if let Account::Server(a) = &mut v.account {
                    a.reviews.tab = 4;
                }
            });
            reviews::load_list();
        }
        "week" => navigate(3, None),
        "finance" => navigate(4, None),
        "evidence" => {
            alerts::close();
            if VIEW.with_borrow(|s| {
                s.as_ref()
                    .and_then(|v| v.account.live())
                    .is_some_and(|a| a.space.profile.member.role == core_types::Role::DeptLead)
            }) {
                expenses::handle("expense-list-open");
            } else {
                receipts::handle("rc-queue");
            }
        }
        _ if key.starts_with("item-") => open_tasks(),
        _ if key.starts_with("hit-") => {
            if let Ok(i) = key[4..].parse() {
                hit(i)
            }
        }
        _ if key.starts_with("doc-") => {
            if let Ok(id) = key[4..].parse() {
                reviews::open_notification(id);
            }
        }
        _ if key.starts_with("source-") => {
            if let Some(id) = key[7..].get(..36) {
                record(id)
            }
        }
        _ if key.starts_with("event-") => {
            if let Some((t, id)) = key[6..].split_once('-')
                && let Ok(t) = t.parse()
            {
                calendar::jump(None, Some((json!(id), t)));
            }
        }
        _ if key.starts_with("toggle-") => {
            let mut parts = key[7..].splitn(3, '-');
            if let (Some(rev), Some(done), Some(id)) = (parts.next(), parts.next(), parts.next()) {
                save(
                    json!(id),
                    json!({"revision":rev.parse::<i32>().ok(),"done":done=="true"}),
                );
            }
        }
        _ => settings::handle(key),
    }
    true
}

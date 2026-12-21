use super::*;
use crate::{
    calendar::*,
    meeting::{esc, raw, rows},
};
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlSelectElement, HtmlTextAreaElement};
thread_local! {
 static DRAG:Cell<Option<(i64,Option<usize>)>>=const{Cell::new(None)};
 static RETRY:RefCell<Option<(TermId,Value,String)>>=const{RefCell::new(None)};
 static SAVING:Cell<Option<u64>>=const{Cell::new(None)};
}
pub(super) fn reset() {
    RETRY.set(None);
    SAVING.set(None);
    DRAG.set(None)
}
fn get<T>(f: impl FnOnce(&Desk) -> T) -> Option<T> {
    VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        (v.page == 3).then_some(())?;
        #[cfg(feature = "mobile")]
        if let Some(d) = &v.demo_calendar {
            return Some(f(d));
        }
        Some(f(&v.account.live()?.calendar))
    })
}
fn edit(reset: bool, panel: Option<bool>, f: impl FnOnce(&mut Desk)) {
    change(reset, |v| {
        #[cfg(feature = "mobile")]
        if v.page == 3
            && let Some(d) = &mut v.demo_calendar
        {
            f(d);
            if let Some(p) = panel {
                v.panel = p;
            }
            return;
        }
        if let Account::Server(a) = &mut v.account
            && v.page == 3
        {
            f(&mut a.calendar);
            if let Some(p) = panel {
                v.panel = p
            }
        }
    })
}
pub(super) fn active() -> bool {
    get(|_| ()).is_some()
}
fn term() -> Option<TermId> {
    VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.term_id))
}
pub(super) async fn request(t: TermId, r: Value) -> Result<Value, String> {
    api::call("calendar", json!({"termId":t,"request":r})).await
}
fn today() -> i64 {
    midnight(js_sys::Date::now() as i64 / 1000)
}
fn present(id: &str) -> bool {
    document().get_element_by_id(id).is_some()
}
fn error(s: &str) {
    if dialog().open() && present("cl-popup-error") {
        notice("cl-popup-error", s)
    } else if present("cl-error") {
        notice("cl-error", s)
    } else if present("cl-status") {
        notice("cl-status", s)
    }
}
fn friendly(e: &str) -> &'static str {
    match e {
        "CALENDAR_INVALID" => "입력 내용과 날짜, 참석자, 연결할 서류를 확인하세요.",
        "OFFLINE_MISS" => "이 달의 일정은 이 기기에 저장되지 않았습니다.",
        "OFFLINE_ONLY" => "연결을 복구한 뒤 처리할 수 있습니다.",
        "CALENDAR_CONFLICT" => "다른 사람이 이 일정을 변경했습니다. 새로고침 후 확인하세요.",
        "ACCESS_REVOKED" => "이 일정에 접근할 권한이 없습니다.",
        _ => "처리할 수 없습니다. 연결을 확인하고 다시 시도하세요.",
    }
}
fn clean(d: &mut Desk) {
    d.quick = None;
    d.draft = None;
    d.selected = None;
    d.error.clear()
}
pub(super) fn reconnected() {
    if get(|d| d.draft.is_none() && d.quick.is_none()) == Some(true) {
        load();
    }
}
pub(super) fn load() {
    let Some(t) = term() else { return };
    let seq = invalidate();
    DRAG.set(None);
    edit(true, Some(false), |d| {
        clean(d);
        d.today = today();
        if d.day == 0 {
            d.day = d.today
        }
        d.loading = true;
    });
    let Some(m) = get(|d| month(d.day)) else {
        return;
    };
    spawn_local(async move {
        let r = request(t, json!({"action":"month","month":m})).await;
        if seq != REQUEST.get() || !active() {
            return;
        }
        if matches!(&r,Err(e) if e=="SESSION_EXPIRED") {
            expired();
            return;
        }
        let inspect = get(|d| d.find.is_some()).unwrap_or_default();
        edit(true, Some(inspect), |d| {
            d.loading = false;
            match r {
                Ok(v) if v["month"] == m => d.set(v),
                _ => {
                    d.set(Value::Null);
                    d.error = friendly(r.as_ref().err().map_or("", String::as_str)).into();
                }
            }
        });
    })
}
pub(super) fn jump(room: Option<String>, selected: Option<(Value, i64)>) {
    if reviews::leaving("page-3") {
        return;
    }
    alerts::close();
    dialog().close();
    change(true, |v| {
        if v.account.allows(3) {
            v.navigate(3);
            v.panel = false;
            if let Account::Server(a) = &mut v.account {
                let d = &mut a.calendar;
                d.only = room;
                if let Some((id, t)) = selected {
                    d.day = midnight(t);
                    d.find = Some((id, t))
                }
            }
        }
    });
    if active() {
        load()
    }
}
fn select(id: &str) -> String {
    by(id).unchecked_into::<HtmlSelectElement>().value()
}
fn date_input(id: &str, all: bool) -> Option<i64> {
    let value = input(id).value();
    let d = core_accounting::expense::planned_date(&value)?;
    let time = if all {
        0
    } else {
        let v = input(&format!("{id}-time")).value();
        let (h, m) = v.split_once(':')?;
        h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60
    };
    Some(d.midnight().assume_utc().unix_timestamp() - KST + time)
}
fn form() -> Result<Value, &'static str> {
    let Some((mut v, quick, data)) = get(|d| {
        (
            d.draft.clone().unwrap_or_default(),
            d.quick.is_some(),
            d.data.clone(),
        )
    }) else {
        return Err("일정을 다시 열어 주세요.");
    };
    let room = select("cl-room");
    v["room_id"] = if room == "personal" {
        Value::Null
    } else {
        json!(room)
    };
    let all = input("cl-all").checked();
    let title = input("cl-title").value().trim().to_owned();
    let start = date_input("cl-start", all).ok_or("시작 날짜와 시간을 입력하세요.")?;
    let end = if quick {
        start + if all { DAY } else { 3600 }
    } else {
        date_input("cl-end", all).ok_or("종료 날짜와 시간을 입력하세요.")?
            + if all { DAY } else { 0 }
    };
    if start >= end || end - start > 366 * DAY {
        return Err("종료는 시작보다 늦고 기간은 366일 이내여야 합니다.");
    }
    let f = &mut v["details"];
    f["title"] = json!(title);
    f["all_day"] = json!(all);
    f["start"] = json!(start);
    f["end"] = json!(end);
    if !quick {
        f["repeat"] = json!(select("cl-repeat"));
        f["meeting"] = json!(select("cl-kind") == "meeting");
        f["description"] = json!(
            by("cl-desc")
                .unchecked_into::<HtmlTextAreaElement>()
                .value()
        );
        f["location"] = json!(input("cl-location").value());
        f["reminder"] = json!(select("cl-alarm").parse::<i64>().ok().filter(|n| *n > 0));
        let doc = select("cl-doc");
        f["record_id"] = json!((!doc.is_empty()).then_some(doc));
        f["attendees"] = json!(
            rows(&data["rooms"])
                .iter()
                .filter(|r| r["id"] == room)
                .flat_map(|r| rows(&r["members"]))
                .filter(|p| input(&format!("cl-who-{}", raw(&p["id"]))).checked())
                .map(|p| &p["id"])
                .collect::<Vec<_>>()
        );
    }
    Ok(v)
}
fn save(v: Value, delete: bool) {
    if raw(&v["details"]["title"]).is_empty() {
        error("일정 제목을 입력하세요.");
        return;
    }
    #[cfg(feature = "mobile")]
    if term().is_none() && !delete {
        edit(true, Some(false), |d| {
            clean(d);
            d.preview_add(v);
        });
        return;
    }
    let Some(term) = term() else { return };
    let mut body = json!({"revision":v["revision"]});
    if !delete {
        body["details"] = v["details"].clone();
        body["room_id"] = v["room_id"].clone();
    }
    let mut job = json!({"action":if delete{"delete"}else{"save"},"id":v["id"],"body":body});
    let Some(key) = RETRY
        .with_borrow(|r| {
            r.as_ref()
                .filter(|(t, j, _)| *t == term && *j == job)
                .map(|(_, _, k)| k.clone())
        })
        .or_else(reviews::request_key)
    else {
        return;
    };
    RETRY.set(Some((term, job.clone(), key.clone())));
    job["key"] = json!(key);
    let seq = invalidate();
    SAVING.set(Some(seq));
    error("저장 중…");
    spawn_local(async move {
        let r = request(term, job).await;
        if SAVING.get() == Some(seq) {
            SAVING.set(None)
        }
        if seq != REQUEST.get() || !active() {
            return;
        }
        match r {
            Ok(_) => {
                RETRY.set(None);
                dialog().close();
                edit(false, Some(false), |d| {
                    if !delete {
                        let cal = v["room_id"].as_str().unwrap_or("personal");
                        d.hidden.remove(cal);
                        let start = v["details"]["start"].as_i64().unwrap_or(d.day);
                        if v["details"]["repeat"] == "none" || v["id"].is_null() {
                            d.day = midnight(start)
                        }
                    }
                });
                load();
                alerts::poll_calendar();
            }
            Err(e) if e == "SESSION_EXPIRED" => expired(),
            Err(e) => error(friendly(&e)),
        }
    })
}
fn export(action: &str) {
    let Some(t) = term() else { return };
    let op = action.to_owned();
    let seq = REQUEST.get();
    spawn_local(async move {
        let result = request(t, json!({"action":op})).await;
        if seq != REQUEST.get() || !dialog().open() || !present("cl-popup-error") {
            return;
        }
        match result {
            Ok(v) if op == "export" => {
                if let Err(s) = ledger::save_file(
                    raw(&v["ics"]).as_bytes(),
                    "text/calendar;charset=utf-8",
                    "학생회_일정.ics",
                ) {
                    error(s)
                } else {
                    dialog().close()
                }
            }
            Ok(v) if op == "issue" => {
                popup(
                    "내 구독 주소",
                    format!(
                        r#"<p>주소를 복사해 외부 달력의 URL 구독에 붙여넣으세요. 이 주소를 가진 사람은 개인 일정도 볼 수 있습니다.</p><input id="cl-url" readonly aria-label="구독 주소" value="{}"><p>이 주소는 지금만 표시됩니다. 로그아웃하거나 구독을 해지하면 갱신이 중단됩니다.</p><button id="cl-done">닫기</button>"#,
                        esc(&v["url"])
                    ),
                );
                input("cl-url").select();
            }
            Ok(_) => popup(
                "구독 해지",
                "<p>기존 구독 주소를 해지했습니다.</p><button id=\"cl-done\">닫기</button>".into(),
            ),
            Err(e) if e == "SESSION_EXPIRED" => expired(),
            Err(e) => error(friendly(&e)),
        }
    })
}
fn draft(v: Value, quick: Option<i64>) {
    edit(true, Some(quick.is_none()), |d| {
        d.draft = Some(v);
        d.quick = quick;
    });
    if present("cl-title") {
        focus("cl-title")
    }
}
fn add(start: i64, end: i64, quick: bool) {
    if let Some(v) = get(|d| d.new_event(start, end, start != end)) {
        draft(v, quick.then_some(start))
    }
}
fn slot() -> Option<Slot> {
    get(|d| d.selected.and_then(|i| d.slots.get(i).cloned())).flatten()
}
pub(super) fn handle(id: &str) -> bool {
    if id == "cl-room-open" {
        let room = VIEW.with_borrow(|s| {
            let v = s.as_ref()?;
            Some(v.account.live()?.space.rooms.get(v.sub)?.id.to_string())
        });
        jump(room, None);
        return true;
    }
    if !id.starts_with("cl-") || !active() {
        return false;
    }
    if SAVING.get() == Some(REQUEST.get()) {
        return true;
    }
    // Export uses an independent server request. Keep it available while
    // the month grid is reloading after a change.
    match id {
        "cl-ics" => {
            popup(
                "일정 내보내기",
                r#"<p>필터와 관계없이 이 임기에서 볼 수 있는 전체 일정, 개인 일정과 마감이 포함됩니다.</p>
                <button id="cl-export" class="primary">ICS 파일 저장</button>
                <hr><h3>읽기 전용 구독</h3>
                <p>새 주소를 발급하면 이전 주소는 만료됩니다. 주소를 공유하면 개인 일정도 노출됩니다.</p>
                <button id="cl-issue">구독 주소 발급</button> <button id="cl-revoke">구독 해지</button>
                <div id="cl-popup-error" role="alert"></div>"#.into(),
            );
            return true;
        }
        "cl-export" | "cl-issue" | "cl-revoke" => {
            export(&id[3..]);
            return true;
        }
        "cl-done" => {
            dialog().close();
            label("dialog-body", "");
            return true;
        }
        _ => {}
    }
    let Some(day) = get(|d| d.day) else {
        return false;
    };
    if get(|d| d.loading).unwrap_or(false) {
        return true;
    }
    match id {
        "cl-month" | "cl-list" => edit(true, Some(false), |d| {
            clean(d);
            d.list = id == "cl-list";
        }),
        "cl-prev" | "cl-next" | "cl-today" | "cl-retry" | "cl-refresh" => {
            let next = match id {
                "cl-prev" => first(first(day) - DAY),
                "cl-next" => first(first(day) + 32 * DAY),
                "cl-today" => get(|d| d.today)
                    .filter(|_| term().is_none())
                    .unwrap_or_else(today),
                _ => day,
            };
            if (1970..=9998).contains(&date(next).year()) {
                edit(term().is_none(), Some(false), |d| {
                    clean(d);
                    d.day = next
                });
                load();
            }
        }
        "cl-cancel-move" => {
            dialog().close();
            edit(false, Some(false), clean);
        }
        "cl-cancel" => edit(true, Some(false), clean),
        "cl-new" | "cl-day-add" => add(day, day, false),
        "cl-save" | "cl-expand" => match form() {
            Ok(v) if id == "cl-expand" => draft(v, None),
            Ok(v) => save(v, false),
            Err(s) => error(s),
        },
        "cl-edit" => {
            if let Some(e) = slot().filter(Slot::movable) {
                draft(e.data, None)
            }
        }
        "cl-remove" => {
            if let Some(e) = slot().filter(Slot::movable) {
                let scope = if e.data["details"]["repeat"] != "none" {
                    "반복 일정 전체"
                } else {
                    "일정"
                };
                popup(
                    "일정 삭제",
                    format!(
                        r#"<p>‘{}’ {scope}를 삭제할까요?</p><button id="cl-done">취소</button>
                    <button id="cl-delete">삭제</button><div id="cl-popup-error" role="alert"></div>"#,
                        crate::view::plain(&e.title)
                    ),
                );
            }
        }
        "cl-delete" => {
            if let Some(e) = slot().filter(Slot::movable) {
                save(e.data, true)
            }
        }
        "cl-source" => {
            if let Some(e) = slot()
                && let Ok(id) = raw(&e.data["document_id"]).parse()
            {
                reviews::open_notification(id);
            }
        }
        "cl-expense" => {
            if let Some(e) = slot()
                && let Ok(id) = raw(&e.data["expense_id"]).parse()
            {
                receipts::from_calendar(id);
            }
        }
        "cl-minutes" | "cl-doc-open" => {
            if let Some(e) = slot() {
                let source = if e.locked() {
                    &e.data
                } else {
                    &e.data["details"]
                };
                if let Ok(id) = raw(&source["record_id"]).parse() {
                    navigate_then(7, None, Some(Read::Record { id }));
                }
            }
        }
        "cl-move" => {
            if let Some(v) = get(|d| d.draft.clone()).flatten() {
                save(v, false)
            }
        }
        _ if id.starts_with("cl-filter-") => {
            if let Ok(i) = id[10..].parse::<usize>() {
                edit(true, Some(false), |d| {
                    clean(d);
                    if let Some((name, _, _)) = d.calendars().get(i)
                        && !d.hidden.remove(name)
                    {
                        d.hidden.insert(name.clone());
                    }
                });
            }
        }
        _ if id.starts_with("cl-day-") => {
            if let Ok(t) = id[7..].parse() {
                if cfg!(feature = "mobile") {
                    edit(true, Some(false), |d| {
                        clean(d);
                        d.day = t;
                    });
                } else {
                    add(t, t, true)
                }
            }
        }
        _ if id.starts_with("cl-more-") => {
            if let Ok(t) = id[8..].parse() {
                edit(true, Some(true), |d| {
                    clean(d);
                    d.day = t
                });
            }
        }
        _ if id.starts_with("cl-item-") => {
            if let Some(i) = by(id)
                .get_attribute("data-slot")
                .and_then(|s| s.parse::<usize>().ok())
            {
                edit(true, Some(true), |d| {
                    clean(d);
                    d.selected = Some(i)
                });
            }
        }
        _ => return false,
    }
    true
}
fn cell(e: &Event) -> Option<i64> {
    target(e)?
        .closest("[data-day]")
        .ok()??
        .get_attribute("data-day")?
        .parse()
        .ok()
}
fn move_event(i: usize, delta: i64) {
    let Some(mut e) = get(|d| d.slots.get(i).cloned())
        .flatten()
        .filter(Slot::movable)
    else {
        return;
    };
    let f = &mut e.data["details"];
    for k in ["start", "end"] {
        f[k] = json!(f[k].as_i64().unwrap_or(0) + delta)
    }
    if f["repeat"] != "none" {
        edit(false, Some(false), |d| d.draft = Some(e.data));
        popup(
            "반복 일정 이동",
            format!(
                r#"<p>반복 일정 전체를 {}일 {} 이동할까요?</p><button id="cl-cancel-move">취소</button> <button id="cl-move">이동</button><div id="cl-popup-error"></div>"#,
                delta.abs() / DAY,
                if delta < 0 { "앞으로" } else { "뒤로" }
            ),
        );
    } else {
        save(e.data, false)
    }
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(&dialog(), "close", |_| {
        if !dialog().open() && present("cl-url") {
            label("dialog-body", "")
        }
    });
    let poll = Closure::wrap(Box::new(|| {
        alerts::poll_calendar();
        if VIEW.with_borrow(|s| s.as_ref().is_some_and(|v| v.account.allows(1))) {
            hub::load();
        }
    }) as Box<dyn FnMut()>);
    let _ = window().set_interval_with_callback_and_timeout_and_arguments_0(
        poll.as_ref().unchecked_ref(),
        30000,
    );
    poll.forget();
    listen(doc, "change", |e| {
        let Some(el) = target(&e) else { return };
        match el.id().as_str() {
            "cl-all" => {
                let yes = input("cl-all").checked();
                visible("cl-start-time", !yes);
                if present("cl-end-time") {
                    visible("cl-end-time", !yes)
                }
            }
            "cl-room" if present("cl-members") => {
                let room = select("cl-room");
                if let Some(html) = get(|d| d.members(&room, &Value::Null)) {
                    by("cl-members").set_inner_html(&html)
                }
            }
            _ => (),
        }
    });
    listen(doc, "mousedown", |e| {
        DRAG.set(None);
        if let Some(d) = cell(&e)
            && target(&e).is_some_and(|t| t.closest(".cl-add-day").ok().flatten().is_some())
            && e.dyn_ref::<MouseEvent>().is_some_and(|m| m.button() == 0)
        {
            DRAG.set(Some((d, None)));
        }
    });
    listen(doc, "mouseover", |e| {
        if let Some((a, None)) = DRAG.get()
            && let Some(b) = cell(&e)
        {
            let Some(first_day) = get(|d| first(d.day)) else {
                return;
            };
            let base =
                first_day - i64::from(date(first_day).weekday().number_days_from_sunday()) * DAY;
            for i in 0..42 {
                let d = base + i * DAY;
                let key = format!("cl-day-{d}");
                if present(&key) {
                    class(&key, "cl-range-on", (a.min(b)..=a.max(b)).contains(&d))
                }
            }
        }
    });
    listen(doc, "mouseup", |e| {
        if let Some((a, None)) = DRAG.take() {
            if let Some(b) = cell(&e)
                && a != b
            {
                add(a.min(b), a.max(b), false)
            } else {
                while let Ok(Some(el)) = document().query_selector(".cl-range-on") {
                    let _ = el.class_list().remove_1("cl-range-on");
                }
            }
        }
    });
    listen(doc, "dragstart", |e| {
        if let Some(day) = cell(&e)
            && let Some(i) = target(&e)
                .and_then(|t| t.closest("[data-slot]").ok().flatten())
                .and_then(|el| el.get_attribute("data-slot"))
                .and_then(|s| s.parse().ok())
        {
            DRAG.set(Some((day, Some(i))));
            if let Some(d) = e
                .dyn_ref::<web_sys::DragEvent>()
                .and_then(|e| e.data_transfer())
            {
                let _ = d.set_data("text/plain", "calendar");
            }
        }
    });
    listen(doc, "dragover", |e| {
        if DRAG.get().is_some() && cell(&e).is_some() {
            e.prevent_default()
        }
    });
    listen(doc, "drop", |e| {
        if let Some((a, Some(i))) = DRAG.take()
            && let Some(b) = cell(&e)
            && a != b
        {
            e.prevent_default();
            move_event(i, b - a)
        }
    });
    listen(doc, "dragend", |_| DRAG.set(None));
}

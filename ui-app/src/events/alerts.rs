//! Background sync has its own lifetime. It never invalidates an editor request
//! or replaces the document, inspector, confirmation dialog or input focus.
use super::*;
use crate::inbox::Inbox;
use core_types::{NotificationId, RoomId};
pub(super) mod overlay;

#[derive(serde::Deserialize)]
struct Badge {
    room_id: RoomId,
    name: String,
    count: usize,
    mentions: usize,
    #[serde(default)]
    last_mention: i64,
}
impl Badge {
    fn summary(&self) -> String {
        let mentions = if self.mentions > 0 {
            format!(" · 나를 언급한 메시지 {}건", self.mentions)
        } else {
            String::new()
        };
        format!("새 메시지 {}건{mentions}", self.count)
    }
    fn html(&self) -> String {
        format!(
            r#"<button class="alert-row fresh" id="alert-chat-{}"><span class="alert-glyph">{}</span><span class="alert-copy"><b>{}</b><small>{}</small></span></button>"#,
            self.room_id,
            icon("rooms"),
            crate::view::plain(&self.name),
            self.summary()
        )
    }
}
use std::collections::VecDeque;
use wasm_bindgen::closure::Closure;

#[derive(Default)]
struct Alerts {
    work: Option<Vec<Value>>,
    reminders: Vec<Value>,
    cal_seq: u64,
    term: Option<TermId>,
    inbox: Option<Inbox>,
    rooms: Option<Vec<Badge>>,
    revision: u64,
    offline: bool,
    failed: bool,
    syncing: bool,
    queue: VecDeque<Option<NotificationId>>,
}

thread_local! {
    static ALERTS: RefCell<Alerts> = RefCell::default();
    static SESSION: Cell<u64> = const {Cell::new(0)};
    static TOAST: Cell<u64> = const {Cell::new(0)};
}

pub(super) fn reset() {
    let generation = SESSION
        .get()
        .wrapping_add(1)
        .max(js_sys::Date::now() as u64);
    SESSION.set(generation);
    close();
    notice("alert-toast", "");
    let term = VIEW.with_borrow(|s| {
        let account = &s.as_ref()?.account;
        if !account.allows(1) {
            return None;
        }
        Some(account.live()?.space.profile.member.term_id)
    });
    ALERTS.set(Alerts {
        term,
        ..Default::default()
    });
    overlay::sync();
    paint();
    if let Some(term) = term {
        poll_calendar();
        refresh(None);
        update_rooms();
        spawn_local(listen_for_changes(generation, term));
    } else if let Some(term) = VIEW.with_borrow(|s| {
        let m = s.as_ref()?.account.live()?.space.profile.member;
        (!m.archived && m.role == core_types::Role::Auditor).then_some(m.term_id)
    }) {
        spawn_local(listen_for_changes(generation, term));
    }
}

async fn listen_for_changes(generation: u64, term: TermId) {
    let mut retry = 3000;
    while SESSION.get() == generation {
        let event = api::call("wait_for_notification", json!({"termId":term})).await;
        if SESSION.get() != generation {
            return;
        }
        let offline = event.is_err();
        if offline || connection::offline() {
            connection::poll(true);
        }
        ALERTS.with_borrow_mut(|a| a.offline = offline);
        let kind = event.as_ref().ok().and_then(Value::as_str);
        if kind != Some("chat") {
            refresh(None);
            if !offline && ALERTS.with_borrow(|a| a.term.is_some()) {
                hub::load();
            }
        }
        if matches!(kind, Some("sync" | "chat")) {
            if kind == Some("chat") && ALERTS.with_borrow(|a| a.term.is_some()) {
                hub::load();
            }
            update_rooms();
            chat::refresh();
        }
        if offline {
            let pause = js_sys::Promise::new(&mut |resolve, _| {
                let _ =
                    window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, retry);
            });
            let _ = wasm_bindgen_futures::JsFuture::from(pause).await;
            retry = (retry * 2).min(30000);
        } else {
            retry = 3000;
        }
    }
}

// Serialize snapshots and read receipts. A delayed background response must
// never roll back a newer badge or race a pending mark-as-read.
pub(super) fn reconnected() {
    refresh(None);
    update_rooms();
    poll_calendar();
}
fn refresh(read: Option<NotificationId>) {
    let start = ALERTS.with_borrow_mut(|a| {
        let term = a.term?;
        if read.is_some() || a.queue.is_empty() {
            a.queue.push_back(read);
        }
        if a.syncing {
            return None;
        }
        a.syncing = true;
        Some(term)
    });
    let Some(term) = start else {
        return;
    };
    let generation = SESSION.get();
    spawn_local(async move {
        while let Some(read) = ALERTS.with_borrow_mut(|a| a.queue.pop_front()) {
            let response = api::call("notifications", json!({"termId":term,"read":read})).await;
            if SESSION.get() != generation {
                return;
            }
            if matches!(
                response.as_ref().err().map(String::as_str),
                Some("SESSION_EXPIRED" | "ACCESS_REVOKED")
            ) {
                ALERTS.with_borrow_mut(|a| a.syncing = false);
                if !BUSY.get() {
                    expired();
                }
                return;
            }
            let data = response
                .ok()
                .and_then(|value| serde_json::from_value::<Inbox>(value).ok());
            let news = ALERTS.with_borrow_mut(|a| {
                a.failed = data.is_none();
                let data = data?;
                let old = a.inbox.replace(data)?;
                let new = a.inbox.as_ref()?;
                let item = new.notifications.iter().find(|item| {
                    item.unread()
                        && !old
                            .notifications
                            .iter()
                            .any(|prev| prev.id == item.id && prev.unread())
                })?;
                Some((item.category(), item.summary()))
            });
            overlay::sync();
            if let Some((category, text)) = news
                && hub::enabled(category)
                && by("alerts").hidden()
            {
                toast(&text);
            }
            if read.is_some() && ALERTS.with_borrow(|a| a.failed) {
                notice(
                    "warning",
                    "알림을 읽음으로 표시하지 못했습니다. 연결을 확인해 주세요.",
                );
            }
            paint();
        }
        ALERTS.with_borrow_mut(|a| a.syncing = false);
    });
}

fn toast(text: &str) {
    let id = TOAST.get().wrapping_add(1);
    TOAST.set(id);
    notice("alert-toast", text);
    let hide = Closure::once_into_js(move || {
        if TOAST.get() == id {
            notice("alert-toast", "");
        }
    });
    let _ =
        window().set_timeout_with_callback_and_timeout_and_arguments_0(hide.unchecked_ref(), 4000);
}

pub(super) fn badges() {
    ALERTS.with_borrow(|a| {
        if let Ok(items) = document().query_selector_all(".ch-count") {
            for i in 0..items.length() {
                if let Some(e) = items
                    .get(i)
                    .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
                {
                    e.set_hidden(true);
                }
            }
        }
        for r in a.rooms.iter().flatten() {
            let id = format!("ch-count-{}", r.room_id);
            if document().get_element_by_id(&id).is_some() {
                notice(
                    &id,
                    &format!("{}{}", if r.mentions > 0 { "@" } else { "" }, r.count),
                );
                attr(&id, "title", &r.summary());
            }
        }
    });
}

pub(super) fn update_rooms() {
    let generation = SESSION.get();
    let Some((term, rev)) = ALERTS.with_borrow_mut(|a| {
        a.revision += 1;
        Some((a.term?, a.revision))
    }) else {
        return;
    };
    spawn_local(async move {
        let result = api::call(
            "room_chat",
            json!({"termId":term,"roomId":null,"request":{"action":"unread"}}),
        )
        .await;
        if generation != SESSION.get() || !ALERTS.with_borrow(|a| a.revision == rev) {
            return;
        }
        let Some(rooms) = result
            .ok()
            .and_then(|mut v| serde_json::from_value::<Vec<Badge>>(v["rooms"].take()).ok())
        else {
            return;
        };
        let news = ALERTS.with_borrow_mut(|a| {
            let old = a.rooms.replace(rooms)?;
            let item = a.rooms.as_ref()?.iter().find(|b| {
                b.count
                    > old
                        .iter()
                        .find(|r| r.room_id == b.room_id)
                        .map_or(0, |r| r.count)
            })?;
            let mentioned = item.mentions
                > old
                    .iter()
                    .find(|r| r.room_id == item.room_id)
                    .map_or(0, |r| r.mentions);
            Some((
                item.room_id,
                format!("{} · {}", item.name, item.summary()),
                mentioned,
            ))
        });
        overlay::sync();
        if let Some((id, message, mentioned)) = news
            && hub::enabled(if mentioned { "mention" } else { "chat" })
            && !chat::showing(id)
            && by("alerts").hidden()
        {
            toast(&message);
        }
        badges();
        paint();
    });
}

pub(super) fn poll_calendar() {
    let Some(t) = ALERTS.with_borrow(|a| a.term) else {
        return;
    };
    let epoch = SESSION.get();
    let n = ALERTS.with_borrow_mut(|a| {
        a.cal_seq += 1;
        a.cal_seq
    });
    #[cfg(feature = "mobile")]
    if n % 10 == 1 {
        sync_push(false);
    }
    spawn_local(async move {
        let Ok(result) = calendar::request(t, json!({"action":"reminders"})).await else {
            return;
        };
        if SESSION.get() != epoch {
            return;
        }
        let Some(items) = result["items"].as_array() else {
            return;
        };
        let fresh = ALERTS.with_borrow_mut(|a| {
            if a.cal_seq != n {
                return false;
            }
            let changed = items.iter().any(|v| !a.reminders.contains(v));
            a.reminders = items.clone();
            changed
        });
        if fresh && hub::enabled("deadline") {
            toast("일정 알림이 도착했습니다.")
        }
        paint();
    })
}
#[cfg(feature = "mobile")]
pub(super) fn sync_push(ask: bool) {
    let Some(term) = ALERTS.with_borrow(|a| a.term) else {
        if ask {
            label(
                "hb-push-status",
                "현재 임기의 알림 수신 계정에서만 연결할 수 있습니다.",
            )
        }
        return;
    };
    let generation = SESSION.get();
    if ask {
        label(
            "hb-push-status",
            "알림 권한과 서버 연결을 확인하고 있습니다.",
        );
        attr("hb-push", "disabled", "");
    }
    spawn_local(async move {
        let result = api::call("device_push", json!({"termId":term,"ask":ask})).await;
        if SESSION.get() != generation
            || !ask
            || document().get_element_by_id("hb-push-status").is_none()
        {
            return;
        }
        let _ = by("hb-push").remove_attribute("disabled");
        label(
            "hb-push-status",
            match result.as_ref().ok().and_then(Value::as_str) {
                Some("active") => "이 기기에 푸시 알림을 연결했습니다.",
                Some("unconfigured") => {
                    "이 설치 파일에는 Firebase 설정이 없습니다. 앱 안에서 알림을 확인하세요."
                }
                Some("denied") => "Android 설정에서 학생회 업무실의 알림 권한을 허용하세요.",
                Some("server") => "학생회 서버에서 푸시 발송을 설정하지 않았습니다.",
                _ => {
                    "푸시를 연결하지 못했습니다. 인터넷과 Google Play 서비스를 확인하고 다시 시도하세요."
                }
            },
        );
    });
}
fn open_calendar(i: usize) {
    let Some((term, item)) = ALERTS.with_borrow(|a| Some((a.term?, a.reminders.get(i)?.clone())))
    else {
        return;
    };
    let Some(start) = item["start"].as_i64() else {
        return;
    };
    let epoch = SESSION.get();
    calendar::jump(None, Some((item["id"].clone(), start)));
    if !calendar::active() {
        return;
    }
    spawn_local(async move {
        if calendar::request(term, json!({"action":"read","body":item}))
            .await
            .is_ok()
            && epoch == SESSION.get()
        {
            poll_calendar()
        }
    })
}
pub(super) fn work(items: &[Value]) {
    let new = ALERTS.with_borrow_mut(|a| {
        let old = a.work.replace(items.to_vec())?;
        items
            .iter()
            .filter(|r| r["read"] == false && !old.iter().any(|o| o["key"] == r["key"]))
            .map(|r| {
                (
                    crate::meeting::raw(&r["kind"]),
                    crate::meeting::raw(&r["title"]),
                )
            })
            .find(|(k, _)| hub::enabled(k))
    });
    overlay::sync();
    if let Some((_, s)) = new
        && by("alerts").hidden()
    {
        toast(s);
    }
    paint();
}
fn paint() {
    ALERTS.with_borrow(|a| {
        let unread = a.work.iter().flatten().filter(|v|v["read"]==false).count()+a.reminders.len()+a.inbox.as_ref().map_or(0, Inbox::unread)
            + a.rooms.iter().flatten().map(|r| r.count).sum::<usize>();
        let count = match unread {
            0 => String::new(),
            1..=99 => unread.to_string(),
            _ => "99+".into(),
        };
        notice("alert-count", &count);
        let title = if a.term.is_none() {
            "알림".into()
        } else {
            format!("알림 · 읽지 않음 {unread}건")
        };
        attr("bell", "aria-label", &title);
        attr("bell", "title", &title);
        class("bell", "disconnected", a.failed || a.offline);
        let message = if a.failed {
            "알림을 불러오지 못했습니다. 새로고침해 주세요.".into()
        } else if a.offline {
            "실시간 연결을 복구하고 있습니다.".into()
        } else if a.inbox.is_none() {
            "알림을 불러오는 중입니다.".into()
        } else {
            format!("읽지 않음 {unread}건")
        };
        label("alerts-status", &message);
        class("alerts-status", "alert-error", a.failed || a.offline);
        let mut body: String = a.rooms.iter().flatten().map(Badge::html).collect();
        for (i,r) in a.work.iter().flatten().enumerate(){
            let fresh=if r["read"]==false{"fresh"}else{""};
            body+=&format!(r#"<button class="alert-row {fresh}" id="hb-notice-{i}"><span class="alert-glyph">{}</span><span class="alert-copy"><b>{}</b><small>{}</small></span></button>"#,icon("bell"),crate::meeting::esc(&r["title"]),crate::meeting::esc(&r["info"]));
        }
        for (i,item) in a.reminders.iter().enumerate(){
            let t=item["start"].as_i64().unwrap_or_default();
            body+=&format!(r#"<button class="alert-row fresh" id="alert-cal-{i}"><span class="alert-glyph">{}</span><span class="alert-copy"><b>{}</b><small>일정 · {} {}</small></span></button>"#,icon("calendar"),crate::meeting::esc(&item["title"]),crate::calendar::date(t),crate::calendar::time(t));
        }
        if let Some(inbox) = &a.inbox
            && (body.is_empty() || !inbox.notifications.is_empty())
        {
            body += &inbox.html();
        }
        let list = by("alerts-list");
        let previous = document().active_element().map(|el| el.id());
        let offset = list.scroll_top();
        list.set_inner_html(&body);
        if let Some(id) =
            previous.filter(|s| s.starts_with("alert-open-") || s.starts_with("alert-chat-"))
        {
            if document().get_element_by_id(&id).is_some() {
                focus(&id);
            } else {
                focus("alerts-close");
            }
        }
        list.set_scroll_top(offset);
    });
}

pub(super) fn close() {
    visible("alerts", false);
    attr("bell", "aria-expanded", "false");
}

pub(super) fn handle(id: &str) -> bool {
    if ALERTS.with_borrow(|a| a.term.is_none()) {
        return false;
    }
    match id {
        "bell" | "alert-toast" if by("alerts").hidden() => {
            hub::load();
            poll_calendar();
            notice("alert-toast", "");
            visible("alerts", true);
            attr("bell", "aria-expanded", "true");
            focus("alerts-close");
            refresh(None);
            update_rooms();
        }
        "alerts-refresh" => {
            hub::load();
            poll_calendar();
            refresh(None);
            update_rooms();
        }
        _ if id.starts_with("alert-cal-") => {
            if let Ok(i) = id[10..].parse() {
                open_calendar(i)
            }
        }
        _ if id.starts_with("alert-chat-") => {
            let room = VIEW.with_borrow(|s| {
                let rooms = &s.as_ref()?.account.live()?.space.rooms;
                let key = id.strip_prefix("alert-chat-")?.parse::<RoomId>().ok()?;
                rooms.iter().position(|r| r.id == key)
            });
            close();
            if let Some(i) = room {
                navigate(2, Some(i));
            } else {
                notice("warning", "참여 중인 방 목록을 새로고침해 주세요.");
            }
        }
        "bell" | "alerts-close" => {
            close();
            chat::acknowledge();
            focus("bell");
        }
        _ if id.starts_with("alert-open-") => {
            let selected = ALERTS.with_borrow(|a| {
                let key = id
                    .strip_prefix("alert-open-")?
                    .parse::<NotificationId>()
                    .ok()?;
                a.inbox
                    .as_ref()?
                    .notifications
                    .iter()
                    .find(|n| n.id == key && !n.resolved)
                    .map(|n| (n.id, n.document_id, n.unread(), n.archive()))
            });
            close();
            if let Some((key, doc, unread, archive)) = selected {
                if reviews::leaving(id) {
                    return true;
                }
                if unread {
                    refresh(Some(key));
                }
                if archive {
                    closing::open_archive(doc);
                } else {
                    reviews::open_notification(doc);
                }
            } else {
                notice(
                    "warning",
                    "이 결재 요청은 종료되었습니다. 알림 목록을 다시 확인해 주세요.",
                );
            }
        }
        _ => {
            close();
            return false;
        }
    }
    true
}

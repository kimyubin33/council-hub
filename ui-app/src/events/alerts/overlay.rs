//! Convert unread snapshots to a typed, session-scoped overlay queue.
//! No chat body, credential or window name is sent to the overlay.
use super::*;
use crate::meeting::raw;
use core_types::notifier::{Card, Item, Kind, Snapshot};
thread_local! {
    static REVISION:Cell<u64>=const{Cell::new(0)};
}

pub(in crate::events) fn sync() {
    if cfg!(feature = "mobile") || !api::desktop() {
        return;
    }
    let revision = REVISION.get().wrapping_add(1);
    REVISION.set(revision);
    let prefs = VIEW.with_borrow(|v| {
        let live = v.as_ref()?.account.live()?;
        serde_json::from_value(live.hub["prefs"].clone()).ok()
    });
    let data = ALERTS.with_borrow(|a| Snapshot {
        session: SESSION.get(),
        revision,
        prefs,
        inbox: a
            .inbox
            .as_ref()
            .map(|i| i.notifications.iter().filter_map(|n| n.overlay()).collect()),
        rooms: a.rooms.as_ref().map(|rooms| {
            rooms
                .iter()
                .filter(|r| r.mentions != 0)
                .map(|r| Item {
                    key: format!("alert-chat-{}", r.room_id),
                    card: Card {
                        kind: Kind::Mention,
                        title: r.name.clone(),
                        detail: "나를 언급한 새 메시지가 있습니다.".into(),
                    },
                    count: r.mentions,
                    latest: r.last_mention,
                })
                .collect()
        }),
        work: a.work.as_ref().map(|work| {
            work.iter()
                .filter_map(|v| {
                    if v["read"] != false {
                        return None;
                    }
                    let kind = match raw(&v["kind"]) {
                        "deadline" => Kind::Deadline,
                        "original" => Kind::Original,
                        "delegation" => Kind::Delegation,
                        _ => return None,
                    };
                    Some(Item {
                        key: format!("work-{}", raw(&v["key"])),
                        card: Card {
                            kind,
                            title: raw(&v["title"]).into(),
                            detail: raw(&v["info"]).into(),
                        },
                        count: 1,
                        latest: 0,
                    })
                })
                .collect()
        }),
    });
    spawn_local(async move {
        let _ = api::call("notifier_sync", json!({"data":data})).await;
    });
}
pub(in crate::events) fn preview() {
    if cfg!(feature = "mobile") {
        return;
    }
    let read = |id: &str, default| {
        if document().get_element_by_id(id).is_some() {
            input(id).checked()
        } else {
            default
        }
    };
    let mascot = read("hb-mascot", true);
    let reduced = read("hb-reduced", false);
    let kind = document()
        .get_element_by_id("nt-kind")
        .map(|s| s.unchecked_into::<web_sys::HtmlSelectElement>().value())
        .unwrap_or_else(|| "requested".into());
    spawn_local(async move {
        let result = api::call(
            "notifier_preview",
            json!({"mascot":mascot,"reduced":reduced,"kind":kind}),
        )
        .await;
        let msg = match result.as_ref().err().map(String::as_str) {
            Some("FULL_SCREEN") => "전체 화면을 종료하면 미리 볼 수 있습니다.",
            Some("SHOWING") => "현재 알림을 닫고 다시 시도하세요.",
            Some(_) => "데스크톱 앱에서 알림을 미리 볼 수 있습니다.",
            None => "",
        };
        if document().get_element_by_id("nt-note").is_some() {
            label("nt-note", msg);
        }
    });
}
pub(in crate::events) fn bind() {
    listen(&window(), "notifier-open", |_| {
        spawn_local(async {
            let Ok(route) = api::call("notifier_take", json!({})).await else {
                return;
            };
            if route[0].as_u64() != Some(SESSION.get()) {
                return;
            }
            let key = raw(&route[1]);
            if key == "preview" {
                if VIEW.with_borrow(|v| v.as_ref().is_some_and(|v| v.account.demo())) {
                    dialog().close();
                    action("bell");
                }
                return;
            }
            if dialog().open() || BUSY.get() {
                notice("warning", "작업을 마친 뒤 종 아이콘에서 알림을 확인하세요.");
                return;
            }
            if let Some(work) = key.strip_prefix("work-") {
                let index = ALERTS.with_borrow(|a| {
                    a.work
                        .as_ref()?
                        .iter()
                        .position(|v| v["key"] == work && v["read"] == false)
                });
                if let Some(i) = index {
                    action(&format!("hb-notice-{i}"));
                    return;
                }
            } else if (key.starts_with("alert-open-") || key.starts_with("alert-chat-"))
                && document().get_element_by_id(key).is_some()
            {
                action(key);
                return;
            }
            if by("alerts").hidden() {
                action("bell");
            }
        });
    });
}

//! The overlay has no account state or notification history. Its inputs are
//! plain text and a closed set of local glyphs; it cannot choose a destination.
use crate::{api, dom::*};
use core_types::notifier::{Frame, Kind};
use serde_json::json;
use std::cell::Cell;
use wasm_bindgen_futures::spawn_local;
thread_local! {static SHOWING:Cell<Option<u64>>=const{Cell::new(None)};}

fn icon(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Requested | Kind::Reminder => ("결재", "M5 3h10l4 4v14H5z M14 3v6h5M8 13h8m-8 4h5"),
        Kind::Approved => (
            "결재 결과",
            "M21 12a9 9 0 1 1-9-9 9 9 0 0 1 9 9 M7 12l3 3 7-7",
        ),
        Kind::Rejected => ("결재 결과", "M9 4 3 10l6 6M3 10h11q7 0 7 9"),
        Kind::Mention => (
            "언급",
            "M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0m0-4v6c0 4 5 2 5-2a9 9 0 1 0-4 7",
        ),
        Kind::Deadline => ("기한", "M21 12a9 9 0 1 1-9-9 9 9 0 0 1 9 9 M12 7v5l4 2"),
        Kind::Original => ("증빙", "M5 3h14v18l-3-2-4 2-4-2-3 2z M9 8h6m-6 4h6"),
        Kind::Delegation => ("결재 대행", "M4 7h16l-4-4M20 17H4l4 4"),
        Kind::Summary => ("알림 모음", "M5 6h15M5 12h15M5 18h15"),
    }
}
fn display(frame: Frame) {
    let (category, path) = icon(frame.card.kind);
    label("headline", &frame.card.title);
    label("detail", &frame.card.detail);
    label("category", category);
    attr("glyph", "d", path);
    attr("delivery", "data-face", frame.card.kind.face());
    by("delivery").set_class_name("enter");
    class("delivery", "simple", !frame.mascot);
    let system = window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|q| q.matches());
    class("delivery", "reduced", frame.reduced || system);
    SHOWING.set(Some(frame.id));
}
pub fn start() {
    for (name, open) in [("open", true), ("dismiss-one", false)] {
        listen(&by(name), "click", move |_| {
            if let Some(id) = SHOWING.take() {
                spawn_local(async move {
                    let _ = api::call("notifier_click", json!({"id":id,"open":open})).await;
                });
            }
        });
    }
    listen(&window(), "notifier-exit", |_| {
        SHOWING.set(None);
        class("delivery", "enter", false);
        class("delivery", "exit", true);
    });
    spawn_local(async {
        loop {
            let Ok(value) = api::call("notifier_wait", json!({})).await else {
                break;
            };
            let Ok(frame) = serde_json::from_value::<Frame>(value) else {
                break;
            };
            let id = frame.id;
            display(frame);
            let _ = api::call("notifier_display", json!({"id":id})).await;
            SHOWING.set(None);
            by("delivery").set_class_name("hidden");
            label("headline", "");
            label("detail", "");
        }
    });
}

use super::*;
use crate::rules::lookup::{answer, render};
use core_types::rules::search;
thread_local! {
    static SERIAL:Cell<u32>=const{Cell::new(0x6000_0000)};
    static RUNNING:Cell<Option<TermId>>=const{Cell::new(None)};
}

pub(in crate::events) fn reset() {
    let id = SERIAL.get();
    SERIAL.set(id.wrapping_add(1));
    if let Some(t) = RUNNING.take() {
        spawn_local(async move {
            let _ = api::call(
                "ai_panel",
                json!({"termId":t,"roomId":null,"request":{"action":"cancel","id":id}}),
            )
            .await;
        });
    }
}
pub(in crate::events) fn changed() {
    reset();
    label("ru-answer", "");
    visible("ru-find", true);
    visible("ru-find-stop", false);
}

pub(in crate::events) async fn ask(
    t: TermId,
    id: u32,
    q: &str,
    allow_model: bool,
) -> Result<Value, String> {
    let d = current();
    let results = answer(&d, q, None)?;
    if cfg!(feature = "mobile")
        || !allow_model
        || !by("shell").class_list().contains("local-ai")
        || connection::offline()
        || search::needs_interpretation(q)
        || d["write"] != true
    {
        return Ok(results);
    }
    let value = api::call(
        "ai_panel",
        json!({"termId":t,"roomId":null,"request":{
            "action":"ask","id":id,"question":q,"provider":"ollama","task":"find_rule"
        }}),
    )
    .await?;
    let fresh = current();
    if fresh["edition"] != d["edition"] || fresh["source"] != d["source"] {
        return Err("규율이 바뀌었습니다. 다시 질문하세요.".into());
    }
    if value["search_only"] == true {
        return Ok(results);
    }
    answer(&fresh, q, Some(&value)).map_err(str::to_string)
}
pub(super) fn find() {
    let Some(t) = hub::term() else { return };
    let question = input("ru-ask").value().trim().to_owned();
    if question.is_empty() {
        label("ru-answer", "찾고 싶은 내용을 입력하세요.");
        focus("ru-ask");
        return;
    }
    if RUNNING.get().is_some() {
        return;
    }
    reset();
    let id = SERIAL.get();
    RUNNING.set(Some(t));
    visible("ru-find", false);
    visible("ru-find-stop", true);
    label("ru-answer", "조항을 찾고 있습니다…");
    spawn_local(async move {
        let result = ask(t, id, &question, true).await;
        if SERIAL.get() != id || document().get_element_by_id("ru-answer").is_none() {
            return;
        }
        RUNNING.set(None);
        visible("ru-find", true);
        visible("ru-find-stop", false);
        match result {
            Ok(reply) => by("ru-answer").set_inner_html(&render(&reply, None)),
            Err(e) if matches!(e.as_str(), "SESSION_EXPIRED" | "ACCESS_REVOKED") => hub::error(&e),
            Err(e) => label("ru-answer", &e),
        }
    });
}
pub(in crate::events) fn open(key: &str, edition: Option<u64>) {
    let d = current();
    if edition.is_some_and(|e| d["edition"] != e) {
        notice("warning", "규율이 바뀌었습니다. 다시 질문하세요.");
        return;
    }
    let Ok(b) = parse(ui::source(&d)) else { return };
    let Some((i, n)) = b.chapters.iter().enumerate().find_map(|(i, c)| {
        c.articles
            .iter()
            .find(|a| a.number > 0 && a.key == key)
            .map(|a| (i, a.number))
    }) else {
        return;
    };
    navigate(6, Some(i));
    if let Some(el) = document().get_element_by_id(&format!("ru-{i}-{n}")) {
        el.scroll_into_view();
        let _ = el.class_list().add_1("ru-focus");
    }
}

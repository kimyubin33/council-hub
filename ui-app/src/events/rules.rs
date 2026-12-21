use super::*;
use crate::{rules as ui, view::plain};
use core_types::rules::{LIMIT, parse};
use wasm_bindgen_futures::JsFuture;
pub(super) mod lookup;
thread_local! {
    static FORM:RefCell<Value>=const{RefCell::new(Value::Null)};
}
pub(super) fn clear() {
    FORM.set(Value::Null);
}
fn current() -> Value {
    VIEW.with_borrow(|v| {
        v.as_ref()
            .and_then(|v| v.account.live())
            .map(|a| a.hub["rules"].clone())
            .unwrap_or_default()
    })
}
pub(super) fn article(n: usize) {
    if let Some(i) = ui::bylaw(n) {
        navigate(6, Some(i));
        if let Some(el) = document().get_element_by_id(&format!("ru-{i}-{n}")) {
            el.scroll_into_view();
            let _ = el.class_list().add_1("ru-focus");
        }
    }
}
fn panel(title: &str, html: &str) {
    popup(
        title,
        format!(
            r#"<div class="hb-dialog ru-dialog">{html}<p role="status" id="hb-note"></p></div>"#
        ),
    );
}
pub(super) fn history() {
    let Some(t) = hub::term() else {
        return;
    };
    let n = hub::next();
    clear();
    panel("규율 발의·이력", "<p>의결 기록을 불러오는 중입니다…</p>");
    spawn_local(async move {
        let result = api::call("hub", json!({"termId":t,"request":{"action":"rules"}})).await;
        if !hub::active_dialog(n) {
            return;
        }
        match result {
            Ok(d) => panel("규율 발의·이력", &ui::history(&d)),
            Err(e) => hub::error(&e),
        }
    });
}
fn import() {
    hub::next();
    FORM.set(json!({"base":current()}));
    panel(
        "규율 가져오기",
        r#"<p>내보낸 규율 양식에서 조항을 수정한 UTF-8 Markdown 파일을 선택하세요. 편·장과 조항 번호는 그대로 유지합니다.</p>
    <label>규율 파일 · 최대 48 KiB<input type="file" id="ru-file" accept=".md,text/markdown"></label>
    <button id="ru-preview" class="primary">미리보기</button>"#,
    );
}
fn preview() {
    let Some(file) = input("ru-file").files().and_then(|f| f.get(0)) else {
        label("hb-note", "먼저 .md 파일을 선택하세요.");
        return;
    };
    if file.size() > LIMIT as f64 || !file.name().to_lowercase().ends_with(".md") {
        label("hb-note", "48 KiB 이하의 .md 파일을 선택하세요.");
        return;
    }
    let n = hub::next();
    spawn_local(async move {
        let bytes = JsFuture::from(file.array_buffer()).await;
        if !hub::active_dialog(n) {
            return;
        }
        let Some(src) = bytes
            .ok()
            .and_then(|b| String::from_utf8(js_sys::Uint8Array::new(&b).to_vec()).ok())
        else {
            label(
                "hb-note",
                "읽지 못한 부분이 있습니다. UTF-8 인코딩을 확인하세요.",
            );
            return;
        };
        let mut form = FORM.with_borrow(Clone::clone);
        match ui::preview(&form["base"], &src) {
            Ok(s) => {
                if ui::edition(&form["base"]) == 0 {
                    form["article"] = json!("adopt");
                    form["text"] = json!(src);
                } else {
                    form["file"] = json!(src);
                }
                FORM.set(form);
                panel("규율 미리보기", &s);
            }
            Err(e) => label("hb-note", &format!("읽지 못한 부분 또는 변경 확인\n{e}")),
        }
    });
}
fn check(form: &mut Value) {
    let result = parse(ui::source(&form["base"])).and_then(|b| {
        ui::confirm(
            &b,
            form["article"].as_str().unwrap_or_default(),
            form["text"].as_str().unwrap_or_default(),
        )
    });
    match result {
        Ok(s) => {
            FORM.set(form.take());
            panel("개정 내용 확인", &s);
        }
        Err(e) => label("hb-note", &e),
    }
}
fn submit() {
    let reason = input("ru-reason").value();
    if reason.trim().is_empty() {
        label("hb-note", "제안 이유를 입력하세요.");
        return;
    }
    let form = FORM.with_borrow(Clone::clone);
    if form["base"]["edition"] != current()["edition"] {
        label(
            "hb-note",
            "시행 중인 판이 바뀌었습니다. 최신 원문을 다시 확인하세요.",
        );
        return;
    }
    hub::send(
        "rule_action",
        Value::Null,
        json!({"op":"propose","reason":reason,"edition":form["base"]["edition"],"article":form["article"],"text":form["text"]}),
    );
}
pub(super) fn handle(id: &str) -> bool {
    let Some(op) = id.strip_prefix("ru-") else {
        return false;
    };
    match op {
        "find" => lookup::find(),
        "find-stop" => {
            lookup::changed();
            label("ru-answer", "질문을 중단했습니다.");
        }
        "find-cloud" => assistant::interpret(input("ru-ask").value()),
        _ if op.starts_with("see-") => lookup::open(&op[4..], None),
        "export" => {
            let d = current();
            let name = if ui::edition(&d) == 0 {
                "학생회_운영_규율_v0.1_초안.md".into()
            } else {
                format!("학생회_운영_규율_제{}판.md", ui::edition(&d))
            };
            if ledger::save_file(
                ui::source(&d).as_bytes(),
                "text/markdown;charset=utf-8",
                &name,
            )
            .is_err()
            {
                notice("warning", "규율 원문을 저장하지 못했습니다.");
            }
        }
        "import" => import(),
        "history" | "refresh" | "log" => history(),
        "preview" => preview(),
        "submit" => submit(),
        "check" => {
            let mut f = FORM.with_borrow(Clone::clone);
            f["text"] = json!(
                by("ru-text")
                    .unchecked_into::<web_sys::HtmlTextAreaElement>()
                    .value()
            );
            check(&mut f);
        }
        _ => {
            let Some((kind, key)) = op.split_once('-') else {
                return false;
            };
            match kind {
                "part" => {
                    if let Ok(i) = key.parse::<usize>() {
                        navigate(6, Some(i));
                    }
                }
                "copy" => {
                    let link = format!("rules://{key}");
                    let p = window().navigator().clipboard().write_text(&link);
                    spawn_local(async move {
                        if JsFuture::from(p).await.is_err() {
                            panel(
                                "조항 링크",
                                &format!(
                                    "<p>규율 검색창에 붙여 넣으세요.</p><code>{}</code>",
                                    plain(&link)
                                ),
                            );
                        } else {
                            notice(
                                "warning",
                                "조항 링크를 복사했습니다. 규율 검색창에 붙여 넣으세요.",
                            );
                        }
                    });
                }
                "uses" | "edit" => {
                    let d = current();
                    if let Ok(b) = parse(ui::source(&d))
                        && let Some(a) = b.find(key)
                    {
                        hub::next();
                        if kind == "uses" {
                            panel("이 조항이 쓰이는 곳", &ui::uses(&b, key));
                        } else {
                            FORM.set(json!({"base":d,"article":key}));
                            panel(
                                "개정 발의",
                                &format!(
                                    r#"<p>조항 번호와 제목 형식을 유지하고 수정하세요. 공고 전에 변경 내용을 확인합니다.</p><label>개정안 · Markdown<textarea id="ru-text" rows="10">{}</textarea></label><button class="primary" id="ru-check">변경 내용 확인</button>"#,
                                    plain(a.raw)
                                ),
                            );
                        }
                    }
                }
                "pick" => {
                    let mut form = FORM.with_borrow(Clone::clone);
                    if let Some(raw) = form["file"]
                        .as_str()
                        .and_then(|s| parse(s).ok())
                        .and_then(|b| b.find(key).map(|a| a.raw.to_string()))
                    {
                        form["article"] = json!(key);
                        form["text"] = json!(raw);
                        check(&mut form);
                    }
                }
                "withdraw" => panel(
                    "발의 철회",
                    &format!(
                        r#"<p>발의를 철회하면 이 안건은 표결에서 제외되고 철회 이력은 남습니다.</p><button id="ru-cancel-{}">철회 확정</button>"#,
                        plain(key)
                    ),
                ),
                "sign" | "cancel" => hub::send(
                    "rule_action",
                    Value::Null,
                    json!({"op":if kind=="cancel"{"withdraw"}else{"sign"},"id":key}),
                ),
                _ => return false,
            }
        }
    }
    true
}
pub(super) fn search() {
    VIEW.with_borrow(|v| {
        if let Some(v) = v
            && v.page == 6
            && let Some(a) = v.account.live()
        {
            let html = ui::content(&a.hub["rules"], v.sub, &input("ru-q").value());
            by("ru-body").set_inner_html(&html);
            by("content").set_scroll_top(0);
        }
    });
}

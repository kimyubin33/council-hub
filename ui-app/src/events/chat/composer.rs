use super::*;
use serde::Deserialize;

#[derive(Clone, Deserialize)]
struct Person {
    id: UserId,
    name: String,
    role: Role,
}
#[derive(Default, Deserialize)]
struct Choices {
    people: Vec<Person>,
    documents: Vec<Document>,
    files: Vec<FileLink>,
}

#[derive(Default)]
pub(super) struct Draft {
    pub(super) reply: Option<(MessageId, String)>,
    people: Vec<Person>,
    doc: Option<Document>,
    file: Option<FileLink>,
    local: Option<(File, String)>,
    choices: Choices,
    retry: Option<(Value, String)>,
}
impl Draft {
    fn links(&self) -> Value {
        json!({"reply_to":self.reply.as_ref().map(|r|r.0),
            "mentions":self.people.iter().map(|p|p.id).collect::<Vec<_>>(),
            "document_version":self.doc.as_ref().map(|d|d.id),
            "file_version":self.file.as_ref().map(|f|f.id)})
    }
    fn payload(&mut self, text: &str) -> Option<Value> {
        let body = json!({"body":text,"links":self.links()});
        if self.retry.as_ref().is_none_or(|(old, _)| old != &body) {
            self.retry = Some((body.clone(), reviews::request_key()?));
        }
        Some(json!({"action":"send","body":body,"key":self.retry.as_ref()?.1}))
    }
}
pub(super) fn tags() {
    if !exists("ch-tags") {
        return;
    }
    let chip = |id: &str, label: &str| {
        let label = plain(label);
        format!(
            r#"<button id="ch-clear-{id}" title="{label} 삭제"><span>{label}</span> ×</button>"#
        )
    };
    let out = CHAT.with_borrow(|c| {
        let d = &c.draft;
        let mut out = String::new();
        if let Some((_, text)) = &d.reply {
            out += &chip(
                "reply",
                &format!("↳ {}", text.chars().take(56).collect::<String>()),
            );
        }
        for (i, p) in d.people.iter().enumerate() {
            out += &chip(&i.to_string(), &format!("@{}", p.name));
        }
        if let Some(doc) = &d.doc {
            out += &chip("doc", &format!("#{} · v{}", doc.title, doc.number));
        }
        if let Some(file) = &d.file {
            out += &chip("file", &format!("{} · v{}", file.name, file.number));
        }
        if let Some((file, _)) = &d.local {
            out += &chip("file", &format!("방에 올리기 · {}", file.name()));
        }
        out
    });
    by("ch-tags").set_inner_html(&out);
}
fn choose(s: Scope, kind: &'static str) {
    let title = match kind {
        "people" => "사람 언급",
        "files" => "방 파일 첨부",
        _ => "서류·지출 연결",
    };
    popup(title, r#"<p id="ch-wait">목록을 불러오는 중…</p>"#.into());
    spawn_local(async move {
        let result = s.call(json!({"action":"options"})).await;
        if !s.valid() || !dialog().open() || !exists("ch-wait") {
            return;
        }
        let data = match result {
            Ok(v) => v,
            Err(e) => {
                dialog().close();
                s.error(&e);
                return;
            }
        };
        let Ok(options) = serde_json::from_value::<Choices>(data) else {
            label("ch-wait", "선택 목록을 읽지 못했습니다.");
            return;
        };
        let rows: Vec<String> = match kind {
            "people" => options
                .people
                .iter()
                .map(|p| format!("{} · {}", p.name, p.role.label()))
                .collect(),
            "files" => options
                .files
                .iter()
                .map(|f| format!("{} · v{}", f.name, f.number))
                .collect(),
            _ => options
                .documents
                .iter()
                .map(|d| {
                    format!(
                        "{} · {} · v{}",
                        if d.kind == "expense" {
                            "지출 결의"
                        } else {
                            "서류"
                        },
                        d.title,
                        d.number
                    )
                })
                .collect(),
        };
        CHAT.with_borrow_mut(|c| c.draft.choices = options);
        let mut html = String::from(
            r#"<div class="ch-dialog"><div class="field"><input id="ch-filter" placeholder="목록에서 검색" aria-label="목록 검색"></div><section id="ch-choices">"#,
        );
        if rows.is_empty() {
            html += "<p>선택할 항목이 없습니다.</p>";
        }
        for (i, text) in rows.iter().enumerate() {
            html += &format!(
                r#"<button id="ch-pick-{kind}-{i}">{}</button>"#,
                plain(text)
            );
        }
        html += "</section><button id=\"ch-cancel\">취소</button></div>";
        popup(title, html);
        focus("ch-filter");
    });
}
fn select(kind: &str, i: usize) {
    CHAT.with_borrow_mut(|c| {
        let d = &mut c.draft;
        match kind {
            "people" => {
                if let Some(p) = d.choices.people.get(i)
                    && !d.people.iter().any(|u| u.id == p.id)
                {
                    d.people.push(p.clone());
                }
            }
            "documents" => d.doc = d.choices.documents.get(i).cloned(),
            "files" => {
                d.local = None;
                d.file = d.choices.files.get(i).cloned();
            }
            _ => {}
        }
    });
    dialog().close();
    tags();
    focus("ch-body");
}
fn stage(file: File) {
    if CHAT.with_borrow(|c| c.sending) {
        return;
    }
    if file.size() < 1. || file.size() > 104857600. {
        status("1바이트 이상, 100MB 이하의 파일을 선택하세요.");
        return;
    }
    let Some(key) = reviews::request_key() else {
        return;
    };
    CHAT.with_borrow_mut(|c| {
        c.draft.local = Some((file, key));
        c.draft.file = None;
    });
    status("보내기를 누르면 방의 최상위 폴더에 원본을 저장합니다.");
    tags();
}
async fn submit(s: Scope, text: String) -> Result<(), String> {
    let local = CHAT.with_borrow(|c| c.draft.local.clone());
    if let Some((file, key)) = local {
        let raw = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
            .await
            .map_err(|_| "FILE_INVALID")?;
        if !s.valid() {
            return Ok(());
        }
        let data = BASE64.encode(&js_sys::Uint8Array::new(&raw).to_vec());
        let v=s.files(json!({"action":"upload","key":key,"body":{"parent":null,"name":file.name(),"data":data}})).await?;
        if !s.valid() {
            return Ok(());
        }
        let link: FileLink = serde_json::from_value(
            json!({"id":v["version_id"],"name":file.name(),"number":1,"file_id":v["id"]}),
        )
        .map_err(|_| "FILE_INVALID")?;
        // If sending fails, retry just the message against this exact version.
        CHAT.with_borrow_mut(|c| {
            c.draft.file = Some(link);
            c.draft.local = None;
        });
        tags();
    }
    let job = CHAT
        .with_borrow_mut(|c| c.draft.payload(&text))
        .ok_or("CHAT_INVALID")?;
    s.call(job).await?;
    Ok(())
}
pub(super) fn send(s: Scope) {
    if !s.write || CHAT.with_borrow(|c| c.sending) {
        return;
    }
    let text = area("ch-body").value().trim().to_owned();
    if text.chars().count() > 4000 {
        status("메시지는 4,000자까지 보낼 수 있습니다.");
        return;
    }
    if text.is_empty()
        && CHAT.with_borrow(|c| {
            c.draft.doc.is_none() && c.draft.file.is_none() && c.draft.local.is_none()
        })
    {
        status("메시지를 쓰거나 파일·서류를 첨부하세요.");
        focus("ch-body");
        return;
    }
    area("ch-body").set_read_only(true);
    by("ch-send")
        .unchecked_into::<web_sys::HtmlButtonElement>()
        .set_disabled(true);
    CHAT.with_borrow_mut(|c| c.sending = true);
    status("전송 중…");
    spawn_local(async move {
        let result = submit(s, text).await;
        if !s.valid() {
            return;
        }
        CHAT.with_borrow_mut(|c| c.sending = false);
        area("ch-body").set_read_only(false);
        by("ch-send")
            .unchecked_into::<web_sys::HtmlButtonElement>()
            .set_disabled(false);
        if let Err(e) = result {
            s.error(&e);
            return;
        }
        CHAT.with_borrow_mut(|c| {
            c.draft = Draft::default();
            c.before = None;
            c.query.clear();
            c.thread_before = None;
        });
        input("ch-q").set_value("");
        area("ch-body").set_value("");
        tags();
        status("");
        let feed = by("ch-feed");
        feed.set_scroll_top(feed.scroll_height());
        focus("ch-body");
        refresh();
    });
}
pub(super) fn handle(s: Scope, id: &str) -> bool {
    if !s.write {
        return false;
    }
    if CHAT.with_borrow(|c| c.sending) {
        return true;
    }
    match id {
        "ch-people" => choose(s, "people"),
        "ch-documents" => choose(s, "documents"),
        "ch-files" => choose(s, "files"),
        "ch-upload" => input("ch-file").click(),
        "ch-send" => send(s),
        _ if id.starts_with("ch-clear-") => {
            CHAT.with_borrow_mut(|c| {
                let d = &mut c.draft;
                match &id[9..] {
                    "reply" => d.reply = None,
                    "file" => {
                        d.file = None;
                        d.local = None;
                    }
                    "doc" => d.doc = None,
                    n => {
                        if let Ok(i) = n.parse::<usize>()
                            && i < d.people.len()
                        {
                            d.people.remove(i);
                        }
                    }
                }
            });
            tags();
            status("");
            focus("ch-body");
        }
        _ if id.starts_with("ch-pick-") => {
            if let Some((kind, i)) = id[8..].split_once('-')
                && let Ok(i) = i.parse::<usize>()
            {
                select(kind, i);
            }
        }
        _ => return false,
    }
    true
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(doc, "input", |e| {
        if target(&e).is_some_and(|t| t.id() == "ch-filter") {
            let q = input("ch-filter").value().to_lowercase();
            if let Ok(rows) = by("ch-choices").query_selector_all("button") {
                for i in 0..rows.length() {
                    if let Some(row) = rows
                        .get(i)
                        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
                    {
                        row.set_hidden(
                            !row.text_content()
                                .unwrap_or_default()
                                .to_lowercase()
                                .contains(&q),
                        );
                    }
                }
            }
        }
    });
    listen(doc, "keydown", |e| {
        if !target(&e).is_some_and(|t| t.id() == "ch-body") {
            return;
        }
        let Some(k) = e.dyn_ref::<KeyboardEvent>() else {
            return;
        };
        if k.is_composing() || k.repeat() || k.meta_key() || k.ctrl_key() || k.alt_key() {
            return;
        }
        let kind = match k.key().as_str() {
            "@" => "people",
            "#" => "documents",
            _ => return,
        };
        let body = area("ch-body");
        let pos = body.selection_start().ok().flatten().unwrap_or_default() as usize;
        if pos > 0
            && !body
                .value()
                .encode_utf16()
                .nth(pos - 1)
                .is_some_and(|n| matches!(n, 9 | 10 | 32))
        {
            return;
        }
        if let Some(s) = scope() {
            k.prevent_default();
            choose(s, kind);
        }
    });
    listen(doc, "change", |e| {
        if target(&e).is_some_and(|t| t.id() == "ch-file") {
            let field = input("ch-file");
            let picked = field.files().and_then(|f| f.get(0));
            field.set_value("");
            if let Some(f) = picked {
                stage(f);
            }
        }
    });
    for name in ["dragover", "drop"] {
        listen(doc, name, move |e| {
            if !active() {
                return;
            }
            e.prevent_default();
            if name == "drop"
                && exists("ch-body")
                && !dialog().open()
                && let Some(files) = e
                    .dyn_ref::<DragEvent>()
                    .and_then(|d| d.data_transfer())
                    .and_then(|d| d.files())
            {
                if files.length() != 1 {
                    status("한 번에 한 파일을 첨부하세요.");
                    return;
                }
                if let Some(file) = files.get(0) {
                    stage(file);
                }
            }
        });
    }
}

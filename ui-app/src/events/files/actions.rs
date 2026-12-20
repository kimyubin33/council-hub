use super::*;

pub(super) fn bind(doc: &web_sys::Document) {
    listen(doc, "input", |e| {
        if target(&e).is_some_and(|t| t.id() == "fl-search") {
            let query = input("fl-search").value();
            if let Some(rows) = desk(|d| {
                d.query = query;
                d.rows()
            }) {
                by("fl-body").set_inner_html(&rows)
            }
        }
    });
    listen(doc, "change", |e| {
        match target(&e).map(|t| t.id()).as_deref() {
            Some("fl-sort") => {
                let choice = selected("fl-sort");
                desk(|d| d.sort = choice);
                draw()
            }
            Some("fl-file") => {
                let input = input("fl-file");
                let file = input.files().and_then(|f| f.get(0));
                input.set_value("");
                if let Some(file) = file {
                    upload(file)
                }
            }
            _ => {}
        }
    });
    listen(&dialog(), "cancel", |_| {
        desk(|d| d.pending = None);
    });
    for name in ["dragover", "drop"] {
        listen(doc, name, move |e| {
            if !active() {
                return;
            }
            e.prevent_default();
            if name == "drop"
                && !dialog().open()
                && let Some(files) = e
                    .dyn_ref::<DragEvent>()
                    .and_then(|ev| ev.data_transfer())
                    .and_then(|dt| dt.files())
            {
                if files.length() != 1 {
                    message("한 번에 파일 하나를 선택하세요.");
                    return;
                }
                if let Some(file) = files.get(0) {
                    upload(file)
                }
            }
        });
    }
}
fn selected(id: &str) -> String {
    by(id).unchecked_into::<HtmlSelectElement>().value()
}
fn prompt(title: &str, body: String, button: &str) {
    popup(
        title,
        format!(
            r#"<div class="fl-dialog">{body}<div><button id="fl-cancel">취소</button><button id="fl-confirm" class="primary">{button}</button></div></div>"#
        ),
    );
}
fn queue(mut job: Value, confirm: Option<(&str, String, &str)>) {
    let Some(key) = reviews::request_key() else {
        return;
    };
    job["key"] = json!(key);
    if let Some((title, body, button)) = confirm {
        desk(|d| d.pending = Some(job));
        prompt(title, body, button)
    } else {
        dispatch(job)
    }
}
fn upload(file: File) {
    let Some((term, room)) = scope() else { return };
    let name = file.name();
    let Some((limit, left, parent, old)) = desk(|d| {
        if !d.book.edit || d.trash || d.busy {
            return None;
        }
        Some((
            d.book.max_bytes,
            d.book.quota - d.book.used,
            d.folder,
            d.book
                .files
                .iter()
                .find(|i| i.parent == d.folder && i.name.to_lowercase() == name.to_lowercase())
                .cloned(),
        ))
    })
    .flatten() else {
        return;
    };
    if file.size() < 1. || file.size() > limit as f64 {
        message(&format!("빈 파일이거나 {} 한도를 넘었습니다.", size(limit)));
        return;
    }
    if file.size() > left as f64 {
        message("학생회 전체 저장 공간이 부족합니다.");
        return;
    }
    if old.as_ref().is_some_and(|r| r.folder) {
        message("같은 이름의 폴더가 있습니다.");
        return;
    }
    let seq = invalidate();
    message("파일을 읽는 중입니다…");
    desk(|d| d.busy = true);
    spawn_local(async move {
        let data = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
        if seq != REQUEST.get() || scope() != Some((term, room)) {
            return;
        }
        message("");
        let Ok(data) = data else {
            message("파일을 읽을 수 없습니다.");
            return;
        };
        let mut job = json!({"action":"upload","body":{"name":name,"parent":parent}});
        job["body"]["data"] =
            Value::String(BASE64.encode(&js_sys::Uint8Array::new(&data).to_vec()));
        let confirm = old.map(|r| {
            job["body"]["existing"] = json!(r.id);
            job["body"]["revision"] = json!(r.revision);
            (
                "새 버전으로 올릴까요?",
                format!(
                    "<p><b>{}</b> 파일을 v{}으로 저장합니다. 이전 버전은 그대로 남습니다.</p>",
                    plain(&name),
                    r.version + 1
                ),
                "새 버전으로 올리기",
            )
        });
        queue(job, confirm)
    });
}
fn navigate_folder(parent: Option<FileId>, trash: bool) {
    desk(|d| {
        clear(d);
        d.folder = parent;
        d.trash = trash;
        d.query.clear();
    });
    change(true, |v| v.panel = wide())
}
fn remove(item: Item) {
    let days = desk(|d| d.book.days).unwrap_or(30);
    queue(
        json!({"action":"trash","id":item.id,"body":{"revision":item.revision}}),
        Some((
            "휴지통으로 이동",
            format!(
                "<p><b>{}</b> 항목을 휴지통으로 옮길까요? {days}일 후 영구 삭제됩니다.</p>",
                plain(&item.name)
            ),
            "이동",
        )),
    )
}
fn handle_detail(id: &str) {
    let Some((item, version)) = desk(|d| {
        let f = d.detail.as_ref()?;
        Some((
            f.item.clone(),
            f.versions.get(d.version).cloned().unwrap_or_default(),
        ))
    })
    .flatten() else {
        return;
    };
    match id {
        "fl-delete" if !item.protected => remove(item),
        "fl-recover" => queue(
            json!({"action":"restore","id":item.id,"body":{"revision":item.revision}}),
            None,
        ),
        "fl-revert" => queue(
            json!({"action":"restore","id":item.id,"body":{"revision":item.revision,"version":version["id"]}}),
            Some((
                "이전 버전 복구",
                format!(
                    "<p>v{}을 새 최신 버전으로 저장합니다. 현재 버전도 기록에 남습니다.</p>",
                    version["number"]
                ),
                "복구",
            )),
        ),
        "fl-link" => {
            let options = desk(|d| {
                d.detail.as_ref().map(|f| {
                    f.targets
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            let kind = if t["kind"] == "expense" {
                                "지출"
                            } else {
                                "서류"
                            };
                            format!(
                                r#"<option value="{i}">[{kind}] {} · v{}</option>"#,
                                plain(t["title"].as_str().unwrap_or("")),
                                t["number"]
                            )
                        })
                        .collect::<String>()
                })
            })
            .flatten()
            .unwrap_or_default();
            queue(
                json!({"action":"link","id":item.id,"body":{"revision":item.revision,"version":version["id"]}}),
                Some((
                    "서류·지출 연결",
                    format!(
                        r#"<label>파일 v{}을 연결할 제출본<select id="fl-target">{options}</select></label><p>연결은 기록에 남습니다. 지출에 연결하면 파일을 삭제할 수 없습니다. 영수증 등록과 원본 확인은 정산 화면에서 진행하세요.</p>"#,
                        version["number"]
                    ),
                    "연결",
                )),
            )
        }
        "fl-save" | "fl-preview-large" => {
            desk(|d| d.download = id == "fl-save");
            dispatch(json!({"action":"download","id":item.id,"version":version["id"]}))
        }
        _ => {}
    }
}
fn confirm() {
    let Some(mut req) = desk(|d| d.pending.take()).flatten() else {
        return;
    };
    if req["action"] == "folder" && req["body"]["name"].is_null() {
        let name = input("fl-name").value().trim().to_string();
        if name.is_empty() {
            focus("fl-name");
            desk(|d| d.pending = Some(req));
            return;
        }
        req["body"]["name"] = json!(name);
    }
    if req["action"] == "link" && req["body"]["document"].is_null() {
        let Ok(n) = selected("fl-target").parse::<usize>() else {
            return;
        };
        let Some(doc) = desk(|d| Some(d.detail.as_ref()?.targets.get(n)?["id"].clone())).flatten()
        else {
            return;
        };
        req["body"]["document"] = doc;
    }
    dialog().close();
    dispatch(req)
}
pub(super) fn handle(id: &str) -> bool {
    if id == "dismiss" {
        desk(|d| d.pending = None);
    }
    if !id.starts_with("fl-") || !active() {
        return false;
    }
    if desk(|d| d.busy) == Some(true) {
        return true;
    }
    match id {
        "fl-cancel" => {
            desk(|d| d.pending = None);
            dialog().close()
        }
        "fl-confirm" => confirm(),
        "fl-home" => navigate_folder(None, false),
        "fl-trash" => navigate_folder(None, !desk(|d| d.trash).unwrap_or_default()),
        "fl-layout" => {
            desk(|d| d.grid = !d.grid);
            draw()
        }
        "fl-upload" => input("fl-file").click(),
        "fl-folder" => {
            let parent = desk(|d| d.folder).flatten();
            queue(json!({"action":"folder","body":{"parent":parent}}),Some(("새 폴더",r#"<label>폴더 이름<input maxlength="160" id="fl-name" placeholder="예시 · 행사 준비"></label>"#.into(),"만들기")));
            focus("fl-name");
        }
        "fl-remove-folder" => {
            if let Some(folder) = desk(|d| {
                d.book
                    .files
                    .iter()
                    .find(|r| Some(r.id) == d.folder)
                    .cloned()
            })
            .flatten()
            {
                remove(folder)
            }
        }
        _ => {
            if let Some((prefix, n)) = id.rsplit_once('-')
                && let Ok(i) = n.parse::<usize>()
            {
                if prefix == "fl-version" {
                    desk(|d| d.version = i);
                    preview()
                } else if matches!(prefix, "fl-item" | "fl-path")
                    && let Some(item) = desk(|d| d.items().get(i).cloned()).flatten()
                {
                    if item.folder && item.expires.is_none() {
                        navigate_folder(Some(item.id), false)
                    } else {
                        dispatch(json!({"action":"detail","id":item.id}))
                    }
                }
            } else {
                handle_detail(id)
            }
        }
    }
    true
}

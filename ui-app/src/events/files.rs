use super::*;
use crate::files::{Catalog, Desk, Detail, Item, Preview, size};
use crate::view::plain;
use core_types::{FileId, RoomId};
use data_encoding::BASE64;
use web_sys::{Blob, BlobPropertyBag, DragEvent, File, HtmlSelectElement, Url};
mod actions;

fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    VIEW.with_borrow_mut(|s| {
        let v = s.as_mut()?;
        let Account::Server(live) = &mut v.account else {
            return None;
        };
        (v.page == 2 && v.tab == 1).then(|| f(&mut live.files))
    })
}
fn scope() -> Option<(TermId, RoomId)> {
    VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        let a = v.account.live()?;
        if v.page != 2 || v.tab != 1 {
            return None;
        }
        Some((a.space.profile.member.term_id, a.space.rooms.get(v.sub)?.id))
    })
}
pub(super) fn active() -> bool {
    scope().is_some()
}
fn message(s: &str) {
    desk(|d| {
        d.busy = false;
        d.message = s.into();
    });
    if document().get_element_by_id("fl-status").is_some() {
        label("fl-status", s);
    }
}
fn draw() {
    change(true, |_| {});
}
fn clear(d: &mut Desk) {
    d.detail = None;
    d.preview = Preview::default();
    d.version = 0;
    d.download = false;
    d.message.clear();
    d.pending = None;
}
pub(super) fn found(id: Value) {
    dispatch(json!({"action":"detail","id":id}));
}
pub(super) fn load() {
    dispatch(json!({"action":"list"}));
}

fn dispatch(request: Value) {
    let Some((term, room)) = scope() else { return };
    let seq = invalidate();
    desk(|d| d.busy = true);
    if document().get_element_by_id("fl-status").is_some() {
        label("fl-status", "처리 중입니다…");
    }
    spawn_local(async move {
        let result = api::call(
            "room_files",
            json!({"termId":term,"roomId":room,"request":request}),
        )
        .await;
        if seq != REQUEST.get() || scope() != Some((term, room)) {
            return;
        }
        desk(|d| d.busy = false);
        let data = match result {
            Err(e) if matches!(e.as_str(), "OFFLINE_MISS" | "OFFLINE_ONLY") => {
                message(if e == "OFFLINE_MISS" {
                    "이 기기에 저장된 파일 목록이 없습니다."
                } else {
                    "파일 원본과 변경 기능은 온라인에서 사용할 수 있습니다."
                });
                return;
            }
            Ok(v) if v["room_id"] == json!(room) => v,
            Err(e) if e == "SESSION_EXPIRED" => {
                expired();
                return;
            }
            Err(e) if e == "ACCESS_REVOKED" => {
                reload(term, false);
                return;
            }
            Err(e) if e == "FILE_CONFLICT" || e == "FILE_INVALID" || e == "FILE_MISSING" => {
                desk(|d| {
                    d.pending = None;
                    if request["action"] == "download" && !d.download {
                        d.preview.html = "원본을 확인할 수 없어 미리보기를 중단했습니다.".into();
                    }
                });
                message(match (request["action"].as_str(), e.as_str()) {
                    (_, "FILE_INVALID") => "파일 이름이나 용량을 확인하세요.",
                    (_, "FILE_MISSING") => "파일을 찾을 수 없습니다. 목록을 새로고침하세요.",
                    (Some("download"), _) => "원본 해시가 일치하지 않아 파일을 열 수 없습니다.",
                    (Some("restore"), _) => {
                        "같은 이름이 있거나 버전이 바뀌었습니다. 목록을 확인하세요."
                    }
                    (Some("trash"), _) => {
                        "빈 폴더와 증빙에 연결되지 않은 파일만 삭제할 수 있습니다. 변경된 내역도 확인하세요."
                    }
                    _ => {
                        "같은 이름이 있거나 저장 상태가 바뀌었습니다. 용량과 최신 목록을 확인하세요."
                    }
                });
                draw();
                return;
            }
            _ => {
                if request["key"].is_string() {
                    desk(|d| d.pending = Some(request));
                    popup("처리 결과 확인",r#"<p>응답을 받지 못했습니다. 같은 요청으로 다시 시도하거나 목록을 새로고침하세요.</p><button id="fl-confirm" class="primary">다시 시도</button><button id="fl-cancel">닫기</button>"#.into());
                } else if request["action"] == "download" {
                    desk(|d| {
                        d.preview.html = "서버 연결을 확인하고 버전을 다시 선택하세요.".into()
                    });
                }
                message("서버의 응답을 받지 못했습니다. 방을 새로고침하세요.");
                draw();
                return;
            }
        };
        match request["action"].as_str() {
            Some("list") => {
                let Ok(book) = serde_json::from_value::<Catalog>(data) else {
                    message("파일 목록을 읽을 수 없습니다.");
                    return;
                };
                desk(|d| {
                    d.book = book;
                    if !d
                        .book
                        .files
                        .iter()
                        .any(|r| Some(r.id) == d.folder && r.folder)
                    {
                        d.folder = None;
                    }
                });
                draw();
            }
            Some("detail") => {
                let Ok(detail) = serde_json::from_value::<Detail>(data) else {
                    message("버전 기록을 읽을 수 없습니다.");
                    return;
                };
                if request["id"] != json!(detail.item.id) {
                    return;
                }
                desk(|d| {
                    clear(d);
                    d.detail = Some(detail);
                });
                change(true, |v| v.panel = true);
                preview();
            }
            Some("download") => finish_download(data),
            _ => {
                desk(|d| {
                    clear(d);
                    d.query.clear();
                    d.message = match request["action"].as_str() {
                        Some("upload") => "새 버전을 저장했습니다.",
                        Some("folder") => "새 폴더를 만들었습니다.",
                        Some("link") => "선택한 버전을 서류에 연결했습니다.",
                        Some("trash") => "휴지통으로 이동했습니다.",
                        _ => "복원했습니다.",
                    }
                    .into();
                });
                change(false, |v| v.panel = wide());
                load();
            }
        }
    })
}

fn preview() {
    let req = desk(|d| {
        d.download = false;
        let file = d.detail.as_ref()?;
        let version = file.versions.get(d.version)?;
        if file.item.expires.is_some() {
            return None;
        }
        let ext = suffix(&file.item.name);
        let supported = matches!(
            ext.as_str(),
            "txt" | "md" | "csv" | "log" | "json" | "pdf" | "png" | "jpg" | "jpeg" | "webp" | "gif"
        );
        d.preview = Preview::default();
        if !supported {
            d.preview.html = "내려받은 뒤 해당 프로그램에서 열 수 있습니다.".into();
            return None;
        }
        if version["size"].as_i64()? > 16 * 1024 * 1024 {
            d.preview.html =
                "큰 파일입니다. <button id=\"fl-preview-large\">미리보기 열기</button>".into();
            return None;
        }
        d.preview.html = "미리보기를 준비하고 있습니다…".into();
        Some(json!({"action":"download","id":file.item.id,"version":version["id"]}))
    })
    .flatten();
    change(false, |_| {});
    if let Some(req) = req {
        dispatch(req)
    }
}
fn suffix(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, s)| s.to_ascii_lowercase())
        .unwrap_or_default()
}

fn finish_download(data: Value) {
    let Some(name) = data["name"].as_str() else {
        return;
    };
    let Ok(bytes) = BASE64.decode(data["data"].as_str().unwrap_or_default().as_bytes()) else {
        message("파일을 읽지 못했습니다.");
        return;
    };
    let Some(save) = desk(|d| {
        let f = d.detail.as_ref()?;
        (json!(f.item.id) == data["id"] && f.versions.get(d.version)?["id"] == data["version_id"])
            .then_some(d.download)
    })
    .flatten() else {
        return;
    };
    message("");
    if save {
        desk(|d| d.download = false);
        if let Err(e) = ledger::save_file(&bytes, "application/octet-stream", name) {
            message(e)
        }
    } else {
        let p = make_preview(name, &bytes).unwrap_or_else(|| Preview {
            html: "미리보기를 열 수 없습니다. 파일을 내려받아 확인하세요.".into(),
            url: None,
        });
        desk(|d| d.preview = p);
        change(false, |_| {});
    }
}
fn make_preview(name: &str, bytes: &[u8]) -> Option<Preview> {
    let mime = match suffix(name).as_str() {
        "pdf" if bytes.starts_with(b"%PDF-") => "application/pdf",
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        "gif" if bytes.starts_with(b"GIF8") => "image/gif",
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "image/webp",
        "txt" | "md" | "log" | "csv" | "json" => {
            let value = std::str::from_utf8(bytes).ok()?;
            let mut content = plain(&value.chars().take(20000).collect::<String>());
            if value.chars().nth(20000).is_some() {
                content += "\n… 앞 20,000자만 표시합니다."
            }
            return Some(Preview {
                html: format!("<pre>{content}</pre>"),
                url: None,
            });
        }
        _ => return None,
    };
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let arr = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence_and_options(&arr, &options).ok()?;
    let url = Url::create_object_url_with_blob(&blob).ok()?;
    let html = if mime == "application/pdf" {
        format!(r#"<iframe title="PDF 미리보기" src="{url}#toolbar=0&view=FitH"></iframe>"#)
    } else {
        format!(r#"<img src="{url}" alt="첨부 이미지 미리보기">"#)
    };
    Some(Preview {
        html,
        url: Some(url),
    })
}
pub(super) fn bind(doc: &web_sys::Document) {
    actions::bind(doc)
}
pub(super) fn handle(id: &str) -> bool {
    actions::handle(id)
}

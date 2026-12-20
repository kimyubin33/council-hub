//! Room-local file browser. All names and titles from the server are escaped.
use crate::view::{icon, plain};
use core_types::FileId;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Deserialize)]
pub struct Item {
    pub id: FileId,
    pub parent: Option<FileId>,
    pub name: String,
    pub folder: bool,
    pub revision: i64,
    pub version: i32,
    pub size: i64,
    pub updated: String,
    pub author: String,
    pub expires: Option<String>,
    pub protected: bool,
}
#[derive(Default, Deserialize)]
pub struct Catalog {
    pub files: Vec<Item>,
    pub trash: Vec<Item>,
    pub edit: bool,
    pub max_bytes: i64,
    pub used: i64,
    pub quota: i64,
    pub days: i32,
}
#[derive(Deserialize)]
pub struct Detail {
    #[serde(flatten)]
    pub item: Item,
    pub versions: Vec<Value>,
    pub links: Vec<Value>,
    pub targets: Vec<Value>,
}

#[derive(Default)]
pub struct Preview {
    pub html: String,
    #[cfg(target_arch = "wasm32")]
    pub url: Option<String>,
}
#[cfg(target_arch = "wasm32")]
impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(url) = &self.url {
            let _ = web_sys::Url::revoke_object_url(url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn item(name: &str) -> Item {
        Item {
            id: FileId::generate(),
            name: name.into(),
            parent: None,
            folder: false,
            author: "가상 부장".into(),
            revision: 3,
            updated: "2026-05-20 13:00".into(),
            version: 2,
            expires: None,
            size: 2100,
            protected: false,
        }
    }
    #[test]
    fn folder_search_grid_and_trash_remain_separate() {
        let mut d = Desk::default();
        let mut folder = item("기획안");
        folder.folder = true;
        let mut child = item("부서 일정.txt");
        child.parent = Some(folder.id);
        assert_eq!(child.revision, 3);
        d.book.files = vec![folder.clone(), child, item("회의록.md")];
        d.book.trash = vec![item("원고.docx")];
        assert!(!d.rows().contains("부서 일정"));
        d.folder = Some(folder.id);
        d.grid = true;
        d.query = "일정.TXT".into();
        assert!(d.rows().contains("부서 일정"));
        assert!(!d.rows().contains("회의록"));
        assert!(d.main().contains("fl-path-0"));
        d.query.clear();
        d.trash = true;
        assert!(d.rows().contains("원고.docx"));
        assert!(!d.rows().contains("부서 일정"));
    }

    #[test]
    fn read_only_and_evidence_panels_omit_delete_and_escape_titles() {
        let mut d = Desk::default();
        let mut file = item("<b>제목.txt");
        file.protected = true;
        d.detail = Some(Detail {
            item: file,
            versions: vec![json!({"number":2,"size":2100,"digest":"hash"})],
            links: vec![json!({"title":"<img>","number":1,"version":2})],
            targets: vec![json!({"title":"다음"})],
        });
        assert!(!d.main().contains("fl-upload"));
        assert!(!d.panel().contains("fl-link"));
        d.book.edit = true;
        assert!(d.main().contains("fl-upload"));
        assert!(d.panel().contains("fl-link"));
        assert!(!d.panel().contains("fl-delete"));
        assert!(d.panel().contains("&lt;b&gt;"));
        assert!(d.panel().contains("&lt;img&gt;"));
    }
}

#[derive(Default)]
pub struct Desk {
    pub book: Catalog,
    pub trash: bool,
    pub folder: Option<FileId>,
    pub detail: Option<Detail>,
    pub preview: Preview,
    pub version: usize,
    pub grid: bool,
    pub sort: String,
    pub query: String,
    pub message: String,
    pub busy: bool,
    #[cfg(target_arch = "wasm32")]
    pub download: bool,
    #[cfg(target_arch = "wasm32")]
    pub pending: Option<Value>,
}

pub fn size(n: i64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MB", n as f64 / 1048576.),
        _ => format!("{:.1} GB", n as f64 / 1073741824.),
    }
}
fn text(v: &Value) -> String {
    plain(v.as_str().unwrap_or_default())
}
fn mark(i: &Item) -> String {
    if i.folder {
        return format!(r#"<span class="fl-icon folder">{}</span>"#, icon("folder"));
    }
    let ext = i.name.rsplit_once('.').map_or("FILE", |(_, e)| e);
    let color = match ext.to_ascii_lowercase().as_str() {
        "pdf" => "coral",
        "xlsx" | "xls" | "csv" => "mint",
        "png" | "gif" | "jpg" | "jpeg" | "webp" => "lilac",
        _ => "blue",
    };
    format!(
        r#"<span class="fl-icon {color}">{}</span>"#,
        plain(&ext.chars().take(4).collect::<String>().to_uppercase())
    )
}

impl Desk {
    pub fn items(&self) -> &[Item] {
        if self.trash {
            &self.book.trash
        } else {
            &self.book.files
        }
    }
    pub fn rows(&self) -> String {
        let query = self.query.trim().to_lowercase();
        let mut entries: Vec<_> = self
            .items()
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                (self.trash || i.parent == self.folder) && i.name.to_lowercase().contains(&query)
            })
            .collect();
        entries.sort_by(|(_, a), (_, b)| {
            b.folder
                .cmp(&a.folder)
                .then_with(|| match self.sort.as_str() {
                    "date" => b.updated.cmp(&a.updated),
                    "size" => b.size.cmp(&a.size),
                    _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                })
        });
        if entries.is_empty() {
            let note = if !query.is_empty() {
                "검색 결과가 없습니다."
            } else if self.trash {
                "휴지통이 비어 있습니다."
            } else if self.book.edit {
                "이곳에 파일을 끌어 놓거나 올리기를 누르세요."
            } else {
                "등록된 파일이 없습니다."
            };
            return format!(
                r#"<div class="fl-empty">{}<p>{note}</p></div>"#,
                icon(if self.trash { "bin" } else { "folder" })
            );
        }
        let mut out = if self.grid {
            r#"<div class="fl-grid">"#.to_string()
        } else {
            format!(
                r#"<div class="fl-table"><div class="fl-head"><span>이름</span><span>올린 사람</span><span>{}</span><span>크기</span><span>버전</span></div>"#,
                if self.trash {
                    "삭제 예정"
                } else {
                    "수정일"
                }
            )
        };
        for (i, row) in entries {
            let name = plain(&row.name);
            let when = plain(row.expires.as_deref().unwrap_or(&row.updated));
            let (amount, version) = if row.folder {
                ("—".into(), "폴더".into())
            } else if row.version == 0 {
                ("—".into(), "예시".into())
            } else {
                (size(row.size), format!("v{}", row.version))
            };
            let pinned = if row.protected { " · 증빙" } else { "" };
            out += &format!(
                r#"<button id="fl-item-{i}" class="fl-item" aria-pressed="{}" title="{name}"><span>{}<b>{name}{pinned}</b></span><span>{}</span><span>{when}</span><span>{amount}</span><span>{version}</span></button>"#,
                self.detail.as_ref().is_some_and(|d| d.item.id == row.id),
                mark(row),
                plain(&row.author)
            );
        }
        out + "</div>"
    }
    fn crumbs(&self) -> String {
        if self.trash {
            return format!("휴지통 · {}일 보관", self.book.days);
        }
        let mut chain = Vec::new();
        let mut next = self.folder;
        while let Some(folder) = next {
            let Some((i, r)) = self
                .book
                .files
                .iter()
                .enumerate()
                .find(|(_, r)| r.id == folder)
            else {
                break;
            };
            chain.push(format!(
                r#"<button id="fl-item-{i}">{}</button>"#,
                plain(&r.name)
            ));
            next = r.parent;
            if chain.len() > self.book.files.len() {
                break;
            }
        }
        chain.push(r#"<button id="fl-home">모든 파일</button>"#.into());
        chain.reverse();
        chain
            .join("<span> / </span>")
            .replace("id=\"fl-item-", "id=\"fl-path-")
    }
    pub fn main(&self) -> String {
        let mut out = format!(
            r#"<section id="fl" class="glass card" aria-busy="{}"><div class="fl-top"><nav aria-label="현재 폴더">{}</nav>"#,
            self.busy,
            self.crumbs()
        );
        if self.book.edit && !self.trash {
            if self.folder.is_some()
                && !self
                    .book
                    .files
                    .iter()
                    .chain(&self.book.trash)
                    .any(|i| i.parent == self.folder)
            {
                out += r#"<button id="fl-remove-folder">빈 폴더 삭제</button>"#;
            }
            out += &format!(
                r#"<button id="fl-folder">{}새 폴더</button><button class="primary" id="fl-upload">{}올리기</button><input hidden id="fl-file" type="file">"#,
                icon("folder"),
                icon("upload")
            );
        }
        let mode = if self.grid { "목록" } else { "격자" };
        let trash = if self.trash {
            "파일로 돌아가기"
        } else {
            "휴지통"
        };
        out += &format!(
            r#"</div><div class="fl-tools"><div class="field">{}<input id="fl-search" aria-label="파일 이름 검색" type="search" maxlength="160" placeholder="이름 검색" value="{}"></div><select id="fl-sort" aria-label="파일 정렬">"#,
            icon("search"),
            plain(&self.query)
        );
        for (key, label) in [("name", "이름순"), ("date", "최신순"), ("size", "크기순")] {
            out += &format!(
                r#"<option value="{key}" {}>{label}</option>"#,
                if self.sort == key { "selected" } else { "" }
            );
        }
        out += &format!(
            r#"</select><button id="fl-layout" class="icon" title="{mode} 보기" aria-label="{mode} 보기">{}</button><button id="fl-trash">{}{trash}</button></div>"#,
            icon(if self.grid { "lines" } else { "grid" }),
            icon(if self.trash { "folder" } else { "bin" })
        );
        let msg = if self.busy {
            "처리 중입니다…"
        } else {
            &self.message
        };
        out += &format!(
            r#"<div id="fl-status" role="status">{}</div><div id="fl-body">{}</div><footer>학생회 전체 {} / {} · 파일당 최대 {}{}</footer></section>"#,
            plain(msg),
            self.rows(),
            size(self.book.used),
            size(self.book.quota),
            size(self.book.max_bytes),
            if self.book.edit && !self.trash {
                " · 끌어 놓기 지원"
            } else {
                ""
            }
        );
        out
    }
    pub fn panel(&self) -> String {
        let Some(detail) = &self.detail else {
            return format!(
                r#"<section class="fl-panel"><div class="fl-empty">{}<h3>파일 선택</h3><p>파일을 선택하면 미리보기와 버전 기록이 여기에 표시됩니다.</p></div></section>"#,
                icon("paper")
            );
        };
        let item = &detail.item;
        let mut out = format!(
            r#"<section class="fl-panel"><h3>{}</h3><small>{} · {}</small>"#,
            plain(&item.name),
            plain(&item.author),
            plain(&item.updated)
        );
        if let Some(expires) = &item.expires {
            out += &format!("<p>{}에 영구 삭제됩니다.</p>", plain(expires));
            if self.book.edit {
                out += r#"<button id="fl-recover" class="primary">원래 위치로 복원</button>"#
            }
            return out + "</section>";
        }
        if let Some(v) = detail.versions.get(self.version) {
            out += &format!(
                r#"<div class="fl-preview">{}</div><button class="primary" id="fl-save">v{} 내려받기 · {}</button>"#,
                self.preview.html,
                v["number"],
                size(v["size"].as_i64().unwrap_or(0))
            );
            if self.version > 0 && self.book.edit {
                out += r#"<button id="fl-revert">이 버전으로 복구</button>"#
            }
            out += r#"<h4>버전 기록</h4>"#;
            for (i, r) in detail.versions.iter().enumerate() {
                let tag = if i == 0 {
                    " · 최신".into()
                } else {
                    String::new()
                };
                let from = r["restored_from"]
                    .as_i64()
                    .map(|n| format!(" · v{n} 복구"))
                    .unwrap_or_default();
                out += &format!(
                    r#"<button class="fl-ver" id="fl-version-{i}" aria-pressed="{}"><b>v{}{tag}</b><span>{}{from}<small>{} · {}</small></span></button>"#,
                    self.version == i,
                    r["number"],
                    text(&r["author"]),
                    text(&r["date"]),
                    size(r["size"].as_i64().unwrap_or(0))
                );
            }
            out += &format!(
                r#"<details><summary>원본 해시 확인</summary><code>SHA-256<br>{}</code></details><h4>연결된 서류·지출</h4>"#,
                text(&v["digest"])
            );
            if detail.links.is_empty() {
                out += "<small>아직 연결된 서류가 없습니다.</small>"
            }
            for l in &detail.links {
                let kind = if l["expense"].is_string() {
                    "지출"
                } else {
                    "서류"
                };
                out += &format!(
                    "<p>{} <small>{kind} v{} · 파일 v{}</small></p>",
                    text(&l["title"]),
                    l["number"],
                    l["version"]
                );
            }
            if self.book.edit && !detail.targets.is_empty() {
                out += r#"<button id="fl-link">선택한 버전 연결</button>"#
            }
        } else {
            out += "<p>원본이 없는 예시 항목입니다. 같은 이름으로 파일을 올리면 첫 버전이 생성됩니다.</p>";
        }
        if item.protected {
            out += "<p>지출 증빙으로 연결되어 삭제할 수 없습니다.</p>"
        } else if self.book.edit {
            out += r#"<button id="fl-delete" class="fl-danger">휴지통으로 이동</button>"#
        }
        out + "</section>"
    }
}

//! Presentation only. The composer and the timeline live in separate DOM
//! nodes so that an incoming read receipt never interrupts Korean input.
use crate::view::{icon, plain};
use core_types::{FileId, FileVersionId, MessageId, RecordId, Role, RoomId, UserId};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
pub struct FileLink {
    pub file_id: FileId,
    pub id: FileVersionId,
    pub name: String,
    pub number: i32,
}
#[derive(Deserialize, Clone)]
pub struct Document {
    pub id: RecordId,
    pub title: String,
    pub kind: String,
    pub number: i32,
}
#[derive(Deserialize, Clone)]
pub struct Item {
    pub meeting_id: Option<core_types::MeetingId>,
    pub agenda_number: Option<i32>,
    pub event: Option<String>,
    pub vote_id: Option<core_types::VoteId>,
    #[serde(default)]
    pub locked: bool,
    pub id: MessageId,
    pub room_id: RoomId,
    pub seq: i64,
    pub body: String,
    pub version: i32,
    pub author: String,
    pub role: Option<Role>,
    pub created_by: UserId,
    pub at: i64,
    pub reply_to: Option<MessageId>,
    pub parent: Option<String>,
    pub replies: usize,
    pub readers: usize,
    pub liked: bool,
    pub likes: usize,
    pub deleted: bool,
    pub mentions: Vec<String>,
    pub mentioned: bool,
    pub file: Option<FileLink>,
    pub document: Option<Document>,
}

#[derive(Default, Deserialize)]
pub struct Page {
    pub messages: Vec<Item>,
    pub more: bool,
    pub through: i64,
}
fn stamp(seconds: i64, now: i64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(seconds) else {
        return String::new();
    };
    let t = t.to_offset(time::UtcOffset::from_hms(9, 0, 0).unwrap_or(time::UtcOffset::UTC));
    let day = match (now + 32400).div_euclid(86400) - (seconds + 32400).div_euclid(86400) {
        0 => "오늘".into(),
        1 => "어제".into(),
        _ => t.date().to_string(),
    };
    format!("{day} {:02}:{:02}", t.hour(), t.minute())
}
impl Item {
    fn line(&self, mine: bool, write: bool, compact: bool, thread: bool, now: i64) -> String {
        let id = self.id;
        if let Some(kind) = &self.event {
            let body = plain(&self.body);
            if kind == "vote"
                && let (Some(vote), Some(meeting)) = (self.vote_id, self.meeting_id)
            {
                let number = self.agenda_number.unwrap_or(1);
                return format!(
                    r#"<button class="mt-card" id="mt-poll-{id}" data-id="{meeting}" data-poll="{vote}"><span>{}</span><span><small>안건 {number} · 표결</small><b>{body}</b></span>{}</button>"#,
                    icon("check"),
                    icon("chevron")
                );
            }
            return format!(r#"<div class="mt-divider"><b>{body}</b></div>"#);
        }
        let prefix = if thread { "ct" } else { "ch" };
        let stamp = stamp(self.at, now);
        let author = plain(&self.author);
        let role = self.role.map(Role::label).unwrap_or("구성원");
        let mut html = if compact {
            format!(
                r#"<article class="ch-line compact" aria-label="{author} {stamp}"><time>{}</time><div>"#,
                &stamp[stamp.len().saturating_sub(5)..]
            )
        } else {
            let initial = plain(&self.author.chars().take(1).collect::<String>());
            let tone = if mine { " mine" } else { "" };
            format!(
                r#"<article class="ch-line{tone}"><span class="avatar">{initial}</span><div><header><b>{author}</b><small>{role}</small><time>{stamp}</time></header>"#
            )
        };
        if let (Some(root), Some(text)) = (self.reply_to, self.parent.as_ref())
            && !thread
        {
            html += &format!(
                r#"<button class="ch-quote" id="ch-root-{id}" data-root="{root}">↳ 답글 · {}</button>"#,
                plain(text)
            );
        }
        if self.deleted {
            html += "<p class=\"removed\">삭제된 메시지입니다.</p>";
        } else {
            if !self.mentions.is_empty() {
                let tone = if self.mentioned { " me" } else { "" };
                html += &format!(
                    r#"<div class="ch-mention{tone}">@{}</div>"#,
                    plain(&self.mentions.join("  @"))
                );
            }
            html += &format!("<p>{}</p>", plain(&self.body));
            if let Some(f) = &self.file {
                html += &format!(
                    r#"<button class="ch-card" id="{prefix}-download-{id}" title="파일 내려받기">{}<b>{}</b><small>v{} · 내려받기</small></button>"#,
                    icon("folder"),
                    plain(&f.name),
                    f.number
                );
            }
            if let Some(d) = &self.document {
                let kind = if d.kind == "expense" {
                    "지출 결의"
                } else {
                    "서류"
                };
                html += &format!(
                    r#"<button class="ch-card" id="{prefix}-doc-{id}">{}<b>{}</b><small>{kind} · v{}</small></button>"#,
                    icon("paper"),
                    plain(&d.title),
                    d.number
                );
            }
        }
        html += "<footer>";
        if !thread && self.replies > 0 {
            html += &format!(
                r#"<button id="ch-thread-{id}">답글 {}개</button>"#,
                self.replies
            );
        }
        if !self.deleted {
            if self.likes > 0 {
                html += &format!(r#"<span class="ch-liked">♥ {}</span>"#, self.likes);
            }
            if self.version > 1 {
                html += "<small>수정됨</small>";
            }
            if mine {
                let state = if self.readers == 0 {
                    "전송됨".into()
                } else {
                    format!("읽음 {}", self.readers)
                };
                html += &format!("<small>{state}</small>");
            }
            if write {
                let pressed = self.liked;
                let like = if pressed {
                    "좋아요 취소"
                } else {
                    "좋아요"
                };
                html += r#"<div class="ch-actions">"#;
                if !thread {
                    html += &format!(r#"<button id="ch-reply-{id}">답글</button>"#);
                }
                html += &format!(
                    r#"<button id="{prefix}-like-{id}" aria-pressed="{pressed}">{like}</button>"#
                );
                if !self.body.trim().is_empty() && self.event.is_none() {
                    html +=
                        &format!(r#"<button id="{prefix}-decision-{id}">결정으로 기록</button>"#);
                }
                if mine && !self.locked {
                    html += &format!(
                        r#"<button id="{prefix}-more-{id}" aria-label="메시지 더보기" title="수정 또는 삭제">•••</button>"#
                    );
                }
                html += "</div>";
            }
        }
        html + "</footer></div></article>"
    }
}

impl Page {
    pub fn html(
        &self,
        user: UserId,
        write: bool,
        thread: bool,
        through: Option<i64>,
        now: i64,
    ) -> String {
        if self.messages.is_empty() {
            return "<div class=\"empty\">표시할 메시지가 없습니다.</div>".into();
        }
        let mut html = String::new();
        if self.more {
            let id = if thread { "ct-older" } else { "ch-older" };
            html += &format!(r#"<button class="ch-older" id="{id}">이전 메시지 보기</button>"#);
        }
        let mut last: Option<&Item> = None;
        let mut divided = false;
        for item in self.messages.iter().rev() {
            let mine = item.created_by == user;
            if !divided && !mine && !item.deleted && through.is_some_and(|n| n < item.seq) {
                html += r#"<div id="ch-unread">여기부터 새 메시지</div>"#;
                last = None;
                divided = true;
            }
            let compact = last.is_some_and(|m| {
                m.created_by == item.created_by
                    && !m.deleted
                    && m.event.is_none()
                    && !item.deleted
                    && (0..300).contains(&(item.at - m.at))
            });
            html += &item.line(mine, write, compact, thread, now);
            last = Some(item);
        }
        html
    }
}

pub fn main(write: bool) -> String {
    let mut html = format!(
        r#"<section class="ch-shell">
        <div class="ch-tools"><form id="ch-search"><div class="field">{}<input id="ch-q" maxlength="120" type="search" placeholder="이 방에서 검색" aria-label="대화 검색"></div><button id="ch-find" type="submit">검색</button></form>
        <button id="ch-latest" hidden>최신 대화</button><div id="mt-tools"></div></div>
        <div id="mt-bar" hidden></div>
        <div id="ch-feed" tabindex="0" aria-label="대화 내역"><div class="empty">대화를 불러오는 중…</div></div>
        <button id="ch-jump" hidden>새 메시지 ↓</button>
        <div id="ch-status" role="status" hidden></div>"#,
        icon("search")
    );
    if write {
        html += &format!(
            r##"<section id="ch-composer" class="glass">
            <div id="ch-tags"></div>
            <textarea id="ch-body" rows="2" maxlength="8000" aria-label="메시지" placeholder="메시지를 입력하세요. @로 언급하고 #으로 서류를 연결하세요."></textarea>
            <div class="ch-bar">
            <button id="ch-people" title="사람 언급" aria-label="사람 언급">@</button>
            <button id="ch-documents" title="서류·지출 연결" aria-label="서류·지출 연결">{}</button>
            <button id="ch-files" title="방 파일 첨부">{} 방 파일</button>
            <button id="ch-upload" title="새 파일을 이 방에 올리고 첨부">{} 올리기</button>
            <input type="file" id="ch-file" hidden>
            <small>Shift + Enter 줄바꿈</small><button class="primary" id="ch-send">보내기 {}</button>
            </div></section>"##,
            icon("hash"),
            icon("folder"),
            icon("upload"),
            icon("arrow")
        );
    } else {
        html += "<div class=\"ch-readonly\">읽기 전용 방입니다.</div>";
    }
    html + "</section>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn chat_escapes_handles_collapses_headers_and_hides_write_controls()
    -> Result<(), serde_json::Error> {
        let user = UserId::generate();
        let author = UserId::generate();
        let room = RoomId::generate();
        let messages:Vec<_>=[(3,601),(2,299),(1,0)].into_iter().map(|(seq,at)|json!({
            "id":MessageId::generate(),"room_id":room,"seq":seq,"body":"<img>","version":1,
            "author":"<강>","role":"DEPT_LEAD","created_by":author,"at":at,"replies":0,
            "readers":0,"liked":false,"likes":0,"deleted":false,"mentions":["<홍>"],"mentioned":true,
            "file":{"id":FileVersionId::generate(),"file_id":FileId::generate(),"name":"<script>","number":1},
            "document":{"id":RecordId::generate(),"title":"<공문>","number":1,"kind":"expense"}
        })).collect();
        let page: Page =
            serde_json::from_value(json!({"messages":messages,"more":true,"through":0}))?;
        let item = &page.messages[0];
        assert_eq!(item.room_id, room);
        let Some(file) = &item.file else {
            unreachable!()
        };
        assert_eq!(json!(file.file_id), messages[0]["file"]["file_id"]);
        assert_eq!(json!(file.id), messages[0]["file"]["id"]);
        assert_eq!(
            json!(item.document.as_ref().map(|d| d.id)),
            messages[0]["document"]["id"]
        );
        let html = page.html(user, false, false, Some(page.through), 620);
        assert_eq!(html.matches("여기부터 새 메시지").count(), 1);
        assert_eq!(html.matches("class=\"avatar\"").count(), 2);
        assert!(
            html.contains("&lt;img&gt;")
                && html.contains("지출 결의")
                && !html.contains("<script>")
        );
        assert!(!html.contains("ch-reply") && !main(false).contains("ch-send"));
        assert!(page.html(user, true, false, None, 620).contains("ch-reply"));
        Ok(())
    }
    #[test]
    fn times_use_seoul_midnight() {
        assert_eq!(stamp(53999, 54001), "어제 23:59");
        assert_eq!(stamp(54000, 54001), "오늘 00:00");
    }
}

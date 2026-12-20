//! Server-provided notifications use stable IDs even as new items arrive.
use crate::{
    reviews::date,
    view::{icon, plain},
};
use core_types::{DocumentId, NotificationId};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Inbox {
    pub notifications: Vec<Item>,
}

#[derive(Deserialize)]
pub struct Item {
    pub id: NotificationId,
    pub document_id: DocumentId,
    kind: Kind,
    title: String,
    number: u32,
    round: u32,
    created_at: u64,
    read: bool,
    pub resolved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Archive,
    Requested,
    Reminder,
    Approved,
    Rejected,
}

impl Item {
    pub fn overlay(&self) -> Option<core_types::notifier::Item> {
        use core_types::notifier::{Card, Kind as Notice};
        if !self.unread() {
            return None;
        }
        let kind = match self.kind {
            Kind::Requested => Notice::Requested,
            Kind::Reminder => Notice::Reminder,
            Kind::Approved => Notice::Approved,
            Kind::Rejected => Notice::Rejected,
            Kind::Archive => return None,
        };
        Some(core_types::notifier::Item {
            key: format!("alert-open-{}", self.id),
            count: 1,
            latest: 0,
            card: Card {
                kind,
                title: self.label().into(),
                detail: self.title.clone(),
            },
        })
    }
    pub fn category(&self) -> &'static str {
        match self.kind {
            Kind::Archive => "closing",
            Kind::Requested | Kind::Reminder => "requested",
            Kind::Approved | Kind::Rejected => "result",
        }
    }
    pub fn archive(&self) -> bool {
        matches!(self.kind, Kind::Archive)
    }
    pub fn unread(&self) -> bool {
        !self.resolved && !self.read
    }

    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Requested => "결재 요청",
            Kind::Reminder => "결재 재알림",
            Kind::Approved => "최종 통과",
            Kind::Archive => "보존용 묶음 내려받기",
            Kind::Rejected => "반려",
        }
    }
    pub fn summary(&self) -> String {
        format!("{} · {}", self.label(), self.title)
    }
    fn html(&self) -> String {
        let category = self.category();
        let (class, glyph) = match self.kind {
            Kind::Requested => ("request", "paper"),
            Kind::Reminder => ("reminder", "bell"),
            Kind::Approved | Kind::Archive => ("approved", "check"),
            Kind::Rejected => ("rejected", "close"),
        };
        let state = if self.resolved {
            "종료"
        } else if self.read {
            "읽음"
        } else {
            "안 읽음"
        };
        let body = format!(
            r#"<span class="alert-glyph">{}</span><span class="alert-copy">
            <span class="alert-meta"><strong>{}</strong><time>{}</time></span>
            <b>{}</b><small>v{} · {}차 검토 · {state}</small></span>"#,
            icon(glyph),
            self.label(),
            date(self.created_at),
            plain(&self.title),
            self.number,
            self.round
        );
        if self.resolved {
            format!(r#"<div class="alert-row resolved">{body}</div>"#)
        } else {
            let fresh = if self.unread() { " fresh" } else { "" };
            format!(
                r#"<button class="alert-row {class}{fresh}" data-category="{category}" id="alert-open-{}">{body}</button>"#,
                self.id
            )
        }
    }
}

impl Inbox {
    pub fn unread(&self) -> usize {
        self.notifications.iter().filter(|n| n.unread()).count()
    }
    pub fn html(&self) -> String {
        if self.notifications.is_empty() {
            return format!(
                r#"<div class="alert-empty">{}<b>도착한 알림이 없습니다</b><p>새 메시지와 결재 요청, 처리 결과가 여기에 표시됩니다.</p></div>"#,
                icon("bell")
            );
        }
        self.notifications.iter().map(Item::html).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlay_only_receives_unread_approval_work() -> Result<(), serde_json::Error> {
        for (kind, read, resolved, show) in [
            ("requested", false, false, true),
            ("rejected", false, false, true),
            ("archive", false, false, false),
            ("reminder", false, true, false),
            ("approved", true, false, false),
        ] {
            let item: Item = serde_json::from_value(
                json!({"id":NotificationId::generate(),"document_id":DocumentId::generate(),"title":"제안서","kind":kind,"read":read,"resolved":resolved,"number":1,"round":1,"created_at":1}),
            )?;
            assert_eq!(item.overlay().is_some(), show);
        }
        Ok(())
    }
    #[test]
    fn resolved_history_has_no_review_link_and_titles_are_escaped() -> Result<(), serde_json::Error>
    {
        let id = DocumentId::generate();
        let items: Vec<_> = ["requested", "reminder", "approved", "rejected", "archive"]
            .into_iter()
            .enumerate()
            .map(|(i, kind)| {
                json!({"id":NotificationId::generate(),"document_id":id,"title":"<img src=x>",
                "kind":kind,"resolved":i==0,"read":i==2,"round":1,"number":1,"created_at":0})
            })
            .collect();
        let data: Inbox = serde_json::from_value(json!({"notifications":items}))?;
        let html = data.html();
        assert_eq!(data.unread(), 3);
        assert_eq!(html.matches("alert-open-").count(), 4);
        assert!(data.notifications[4].archive());
        assert!(html.contains("보존용 묶음"));
        assert!(!html.contains("<img"));
        assert!(html.contains("&lt;img src=x&gt;"));
        assert!(html.contains("01.01 09:00"));
        assert_eq!(data.notifications[1].document_id, id);
        assert_eq!(data.notifications[1].summary(), "결재 재알림 · <img src=x>");
        Ok(())
    }
}

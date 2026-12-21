//! Phone navigation reuses the workspace grants, not the role name.
use crate::{
    calendar::{Desk, KST},
    view::{AGENDA, MENU, View, icon},
};
use serde_json::json;
pub const MORE: usize = 8;

pub fn sample_tasks() -> String {
    AGENDA
        .iter()
        .filter(|e| e.3 == 3)
        .map(|(time, title, place, _)| format!("<h3>{title}</h3><p>12월 19일 {time} · {place}</p>"))
        .collect()
}

impl View {
    pub fn bottom_tabs(&self) -> String {
        let active = if self.page >= 4 || (self.page == 2 && self.tab == 1) {
            MORE
        } else {
            self.page
        };
        [
            (0, "home", "홈"),
            (1, "reviews", "결재"),
            (2, "rooms", "대화"),
            (3, "calendar", "일정"),
            (MORE, "grid", "더보기"),
        ]
        .into_iter()
        .filter(|(i, _, _)| self.account.allows(*i))
        .map(|(i, glyph, label)| {
            let badge = if i == 1 && self.account.demo() {
                r#"<span class="count">2</span>"#
            } else {
                ""
            };
            format!(
                r#"<button id="page-{i}" aria-pressed="{}">{}{label}{badge}</button>"#,
                i == active,
                icon(glyph)
            )
        })
        .collect()
    }

    pub fn phone_title(&self) -> String {
        let title = match self.page {
            0 => "홈",
            2 if self.tab == 1 => "파일",
            2 => "대화",
            MORE => "더보기",
            page => MENU[page].1,
        };
        if self.page == 2 && !self.room_picker()
            || (4..=7).contains(&self.page)
            || self.room_picker() && self.tab == 1
        {
            format!(
                r#"<button class="icon" id="m-back" aria-label="{}">{}</button>{title}"#,
                if self.page == 2 && !self.room_picker() {
                    "방 목록으로"
                } else {
                    "더보기로"
                },
                icon("chevron")
            )
        } else {
            title.into()
        }
    }

    pub fn can_capture(&self) -> bool {
        self.account.demo()
            || self.account.live().is_some_and(|a| {
                let m = a.space.profile.member;
                !m.archived
                    && !a.space.profile.read_only
                    && m.department_id.is_some()
                    && matches!(
                        m.role,
                        core_types::Role::DeptLead | core_types::Role::Treasurer
                    )
            })
    }

    pub fn more(&self) -> String {
        let mut out = String::from(r#"<div class="m-menu glass">"#);
        for (permission, id, glyph, name, note) in [
            (2, "m-files", "folder", "파일", "방별 파일"),
            (3, "m-tasks", "check", "할 일", ""),
            (1, "m-camera", "paper", "영수증 촬영", "증빙 등록"),
            (1, "m-unlock", "key", "기기 인증 연습", "체험 전용"),
            (4, "jump-4", "finance", "예산 현황", "읽기 전용"),
            (7, "jump-7", "records", "공식 기록", "모든 방"),
            (6, "jump-6", "rules", "규율", ""),
            (5, "jump-5", "ai", "AI 도우미", ""),
            (1, "m-bell", "bell", "알림", ""),
            (0, "profile", "key", "설정", "내 계정 · 임기"),
        ] {
            if !self.account.allows(permission) {
                continue;
            }
            if (id == "m-unlock" && !self.account.demo())
                || (id == "m-camera" && !self.can_capture())
            {
                continue;
            }
            let arrow = icon("chevron");
            out += &format!(
                r#"<button class="item" id="{id}"><span class="tile">{}</span><b>{name}</b><small>{note}</small>{arrow}</button>"#,
                icon(glyph)
            );
        }
        out + "</div>"
    }
}

// Use the walkthrough's fixed date, never the phone clock or a server workspace.
pub fn sample_calendar() -> Desk {
    let today = 1_797_638_400 - KST; // 2026-12-19 00:00 KST
    let mut desk = Desk {
        today,
        day: today,
        ..Default::default()
    };
    let events = AGENDA.iter().map(|(clock,title,place,kind)| {
        let (h,m)=clock.split_once(':').unwrap_or_default();
        let start=today+h.parse::<i64>().unwrap_or_default()*3600+m.parse::<i64>().unwrap_or_default()*60;
        json!({"starts":[start],"author":"한지우","details":{"start":start,"end":start+3600,"title":title,"location":place,"meeting":*kind==1}})
    }).collect::<Vec<_>>();
    desk.set(json!({"events":events}));
    desk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{calendar::DAY, tests::fixture, view::Account};
    use core_types::Role;

    #[test]
    fn tabs_and_more_follow_the_workspace() {
        let mut v = View::new(Account::Demo, true);
        assert!(!v.panel);
        assert_eq!(v.nav().matches("aria-pressed=\"true\"").count(), 1);
        assert!(sample_tasks().contains("정산 서류 확인"));
        v.navigate(MORE);
        assert_eq!(v.phone_title(), "더보기");
        assert!(v.main().contains("공식 기록") && v.main().contains("규율"));
        v.navigate(4);
        assert!(v.side().is_empty() && v.main().contains("예산 현황"));
        let mut restricted = View::new(fixture(Role::Admin, false), false);
        restricted.navigate(MORE);
        assert!(restricted.demo_calendar.is_none());
        assert!(!restricted.main().contains("m-files") && !restricted.main().contains("공식 기록"));
        assert!(!restricted.account_body().contains("settings-account"));
    }

    #[test]
    fn camera_is_limited_to_current_submitters_and_demo() {
        assert!(View::new(Account::Demo, false).more().contains("m-camera"));
        for role in [Role::DeptLead, Role::Treasurer] {
            assert!(View::new(fixture(role, false), false).can_capture());
            assert!(!View::new(fixture(role, true), false).can_capture());
        }
        for role in [Role::President, Role::Admin, Role::VicePresident] {
            assert!(!View::new(fixture(role, false), false).can_capture());
        }
    }

    #[test]
    fn picker_never_opens_or_marks_the_first_room_read() {
        let mut v = View::new(fixture(Role::DeptLead, false), false);
        v.navigate(2);
        v.select_room(None, 0);
        assert!(v.main().is_empty());
        assert!(v.side().contains("기획부") && !v.side().contains("홍보부"));
        assert!(v.side().contains("공식 기록"));
        assert!(
            v.account
                .live()
                .and_then(|a| a.request(2, v.sub, v.tab))
                .is_none()
        );
        v.select_room(Some(0), 0);
        assert!(v.main().contains("ch-feed") && v.phone_title().contains("방 목록으로"));
        v.select_room(None, 1);
        assert!(v.room_picker() && v.phone_title().contains("파일"));
        assert!(
            v.account
                .live()
                .and_then(|a| a.request(2, v.sub, v.tab))
                .is_none()
        );
    }

    #[test]
    fn dots_agenda_and_preview_are_scoped_to_the_selected_date() {
        let mut d = sample_calendar();
        let initial = d.phone_month(true);
        assert_eq!(initial.matches("일정 있음").count(), 1);
        assert_eq!(initial.matches("data-slot=").count(), 4);
        assert_eq!(initial.matches("id=\"cl-day-").count(), 31);
        let mut event = d.new_event(d.today, d.today + DAY, true);
        event["details"]["title"] = json!("<체험>");
        d.preview_add(event);
        assert_eq!(d.preview_today().0, 5);
        assert!(d.preview_today().1.contains("&lt;체험&gt;"));
        d.day += DAY;
        let tomorrow = d.phone_month(false);
        assert_eq!(tomorrow.matches("일정 있음").count(), 2);
        assert!(tomorrow.contains("&lt;체험&gt;") && !tomorrow.contains("사전 점검"));
        d.hidden.insert("personal".into());
        assert!(!d.phone_month(false).contains("일정 있음"));
        assert_eq!(sample_calendar().preview_today().0, 4);
    }
}

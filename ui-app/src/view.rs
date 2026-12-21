//! Only the explicit walkthrough uses these examples. Never substitute them for a server response.
use crate::live::Live;
use core_types::Role;
pub const MENU: [(&str, &str); 8] = [
    ("home", "현황"),
    ("reviews", "결재"),
    ("rooms", "방"),
    ("calendar", "일정"),
    ("finance", "회계"),
    ("ai", "AI"),
    ("rules", "규율"),
    ("records", "공식 기록"),
];
const LISTS: [&[&str]; 8] = [
    &[],
    &[],
    &[
        "전체 광장",
        "임원실",
        "회계실",
        "기획부",
        "총무부",
        "체육부",
        "홍보부",
        "겨울 학술제",
    ],
    &["전체 일정", "회의", "행사", "할 일"],
    &["예산", "지출", "증빙함", "장부", "통장 대조", "마감·결산"],
    &[],
    &["헌장", "세칙", "부칙", "부록"],
    &["전체", "서류", "장부", "회의록", "보고"],
];
const TABS: [&[&str]; 8] = [
    &[],
    &["내 차례", "진행 중", "통과"],
    &["대화", "파일", "서류", "일정", "예산"],
    &[],
    &[],
    &[],
    &[],
    &[],
];

pub enum Account {
    Demo,
    Server(Box<Live>),
}
impl Account {
    pub fn preview() -> Self {
        Self::Demo
    }
    pub fn live(&self) -> Option<&Live> {
        match self {
            Self::Server(live) => Some(live),
            Self::Demo => None,
        }
    }
    pub fn demo(&self) -> bool {
        matches!(self, Self::Demo)
    }
    pub fn role_label(&self) -> &'static str {
        self.live()
            .map_or(Role::President, |a| a.space.profile.member.role)
            .label()
    }
    pub fn allows(&self, index: usize) -> bool {
        #[cfg(feature = "mobile")]
        if index == crate::mobile::MORE {
            return true;
        }
        let Some((key, _)) = MENU.get(index) else {
            return false;
        };
        index == 0
            || self
                .live()
                .is_none_or(|a| a.space.profile.menus.iter().any(|m| m == key))
    }
}

pub struct View {
    pub account: Account,
    pub page: usize,
    pub sub: usize,
    pub tab: usize,
    pub selected: Option<usize>,
    pub panel: bool,
    #[cfg(feature = "mobile")]
    pub demo_calendar: Option<crate::calendar::Desk>,
}
pub fn plain(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn icon(name: &str) -> String {
    format!(r##"<svg aria-hidden="true"><use href="#i-{name}"/></svg>"##)
}

pub struct Entry {
    kind: &'static str,
    team: &'static str,
    title: &'static str,
    status: &'static str,
    info: &'static str,
    body: &'static str,
}

const EXAMPLES: [Entry; 7] = [
    Entry {
        kind: "서류",
        team: "홍보부",
        title: "겨울 학술제 안내물 제작",
        status: "검토 중",
        info: "180,000원",
        body: "행사 안내 포스터 60부와 입구에 세울 안내판 2개를 제작합니다. 홍보부에서 인쇄 시안을 확인했습니다.",
    },
    Entry {
        kind: "서류",
        team: "체육부",
        title: "동계 체육 행사 물품 구입",
        status: "검토 중",
        info: "245,000원",
        body: "단체 경기 조끼와 팀별 표지판 구입비입니다. 행사 종료 후 물품은 체육부에서 보관합니다.",
    },
    Entry {
        kind: "회의록",
        team: "임원실",
        title: "12월 정기 회의록",
        status: "확정",
        info: "12. 18",
        body: "겨울 학술제 진행 순서와 행사 당일 부서별 담당 구역을 확정했습니다. 정산 서류는 22일까지 제출합니다.",
    },
    Entry {
        kind: "장부",
        team: "총무부",
        title: "학술제 강의실 대관료",
        status: "확정",
        info: "320,000원",
        body: "학생회관 강의실 세 곳의 대관료를 행사 예산에서 지급했습니다. 증빙 번호는 2026-1218-03입니다.",
    },
    Entry {
        kind: "보고",
        team: "기획부",
        title: "학기 말 활동 보고",
        status: "예정",
        info: "12. 22",
        body: "학생회 활동과 부서별 예산 집행 현황을 학과 회의에서 보고합니다.",
    },
    Entry {
        kind: "서류",
        team: "기획부",
        title: "동아리 전시 공간 신청",
        status: "통과",
        info: "12. 16",
        body: "학생회관 1층 전시 공간 사용 신청을 승인했습니다.",
    },
    Entry {
        kind: "서류",
        team: "총무부",
        title: "회계 자료 인쇄 신청",
        status: "진행 중",
        info: "36,000원",
        body: "결산 회의용 인쇄물 30부를 신청했습니다. 부학회장 검토를 기다리고 있습니다.",
    },
];
pub(crate) const AGENDA: [(&str, &str, &str, usize); 4] = [
    ("10:00", "학술제 준비 회의", "학생회실", 1),
    ("14:00", "행사장 사전 점검", "학생회관 1층", 2),
    ("17:30", "부서별 자료 취합", "전체 광장", 3),
    ("19:00", "정산 서류 확인", "총무부", 3),
];

fn tag(status: &str) -> String {
    let color = match status {
        "통과" | "확정" => "green",
        "예정" => "gold",
        _ => "blue",
    };
    format!(r#"<span class="tag {color}">{status}</span>"#)
}
pub fn entry(index: usize, prefix: &str) -> String {
    let e = &EXAMPLES[index];
    let glyph = match e.kind {
        "장부" => "finance",
        "회의록" => "rules",
        "보고" => "calendar",
        _ => "paper",
    };
    format!(
        r#"<button id="{prefix}-{index}" class="item"><span class="tile">{}</span><span class="item-text"><b>{}</b><small>{} · {}</small></span><span class="meta">{}</span>{}</button>"#,
        icon(glyph),
        e.title,
        e.team,
        e.kind,
        e.info,
        tag(e.status)
    )
}

fn agenda(filter: usize) -> String {
    AGENDA.iter().enumerate().filter(|(_,(_,_,_,kind))|filter==0||*kind==filter)
        .map(|(i,(time,title,place,_))| format!(r#"<button id="event-{i}" class="event"><time>{time}</time><span><b>{title}</b><small>{place}</small></span></button>"#)).collect()
}
fn card(title: &str, link: usize, body: String) -> String {
    format!(
        r#"<section class="glass card"><div class="row"><h2>{title}</h2><button class="icon" id="jump-{link}" aria-label="{} 열기">{}</button></div>{body}</section>"#,
        MENU[link].1,
        icon("chevron")
    )
}
fn budget() -> String {
    [("기획부",78),("홍보부",64),("체육부",57),("총무부",49)].iter().map(|(dept,n)|format!(r#"<div class="bar"><span>{dept}</span><progress value="{n}" max="100">{n}%</progress><span>{n}%</span></div>"#)).collect()
}
pub fn empty(note: &str) -> String {
    format!(r#"<div class="empty">{}{note}</div>"#, icon("paper"))
}

fn articles(section: usize) -> String {
    let mut part = 0;
    let mut out = String::new();
    for line in include_str!("../../규율.md").lines() {
        if line.starts_with("# ") {
            part += 1;
        }
        if part != section + 2 || line.trim().is_empty() || line == "---" || line.starts_with("# ")
        {
            continue;
        }
        let line = plain(line);
        if let Some(head) = line.strip_prefix("## ") {
            out.push_str(&format!("<h2>{head}</h2>"));
        } else if let Some((title, text)) = line.strip_prefix("**").and_then(|s| s.split_once("**"))
        {
            out.push_str(&format!("<h3>{title}</h3><p>{text}</p>"));
        } else {
            out.push_str(&format!("<p>{}</p>", line.replace("**", "")));
        }
    }
    out
}

impl View {
    pub fn new(account: Account, wide: bool) -> Self {
        Self {
            #[cfg(feature = "mobile")]
            demo_calendar: account.demo().then(crate::mobile::sample_calendar),
            account,
            page: 0,
            sub: 0,
            tab: 0,
            selected: None,
            panel: wide && !cfg!(feature = "mobile"),
        }
    }
    pub fn navigate(&mut self, page: usize) {
        if self.account.allows(page) {
            #[cfg(feature = "mobile")]
            if let Some(d) = &mut self.demo_calendar {
                d.selected = None;
                d.draft = None;
            }
            if let Account::Server(a) = &mut self.account {
                a.reset();
            }
            self.page = page;
            self.sub = 0;
            self.tab = 0;
            self.selected = None;
            if cfg!(feature = "mobile") {
                self.panel = false;
            }
            if matches!(page, 1..=4) && !self.account.demo() {
                self.panel = false;
            }
            if page == 5 || page == 6 {
                self.panel = false;
            }
        }
    }
    pub fn list(&self) -> &'static [&'static str] {
        if cfg!(feature = "mobile") && self.page == 4 {
            return &["예산 현황"];
        }
        if self.account.demo() {
            LISTS.get(self.page).copied().unwrap_or_default()
        } else {
            &[]
        }
    }
    pub fn tabs(&self) -> &'static [&'static str] {
        if self.account.demo() {
            TABS.get(self.page).copied().unwrap_or_default()
        } else {
            &[]
        }
    }
    pub fn nav(&self) -> String {
        #[cfg(feature = "mobile")]
        {
            self.bottom_tabs()
        }
        #[cfg(not(feature = "mobile"))]
        MENU[..7].iter().enumerate().filter(|(i,_)|self.account.allows(*i))
            .map(|(i,(glyph,label))| {
                let badge=if i==1 && self.account.demo() {r#"<span class="count">2</span>"#}else{""};
                format!(r#"<button id="page-{i}" aria-pressed="{}" title="{label} (Ctrl+{})">{}{label}{badge}</button>"#, self.page==i,i+1,icon(glyph))
            }).collect()
    }
    pub fn side(&self) -> String {
        if cfg!(feature = "mobile") && self.page == 4 {
            return String::new();
        }
        if let Some(a) = self.account.live() {
            return a.side(self);
        }
        if self.list().is_empty() {
            return String::new();
        }
        let mut out = format!(
            "<h2>{}</h2>",
            [
                "",
                "",
                "참여 중인 방",
                "내 일정",
                "회계 업무",
                "",
                "학생회 운영 규율",
                "기록 종류"
            ][self.page]
        );
        if self.page == 2 {
            out.push_str(&format!(
                r#"<button id="all-records">{}공식 기록</button>"#,
                icon("records")
            ));
        }
        for (i, &name) in self.list().iter().enumerate() {
            if self.page == 2 && matches!(i, 3 | 7) {
                out.push_str(if i == 3 {
                    "<h3>부서</h3>"
                } else {
                    "<h3>프로젝트</h3>"
                });
            }
            let glyph = if self.page == 2 {
                "hash"
            } else {
                MENU[self.page].0
            };
            out.push_str(&format!(
                r#"<button id="sub-{i}" aria-pressed="{}">{}{name}</button>"#,
                self.sub == i,
                icon(glyph)
            ));
        }
        out
    }
    fn dashboard(&self) -> String {
        #[cfg(feature = "mobile")]
        let (count, rows) = self
            .demo_calendar
            .as_ref()
            .map(|d| d.preview_today())
            .unwrap_or_default();
        #[cfg(not(feature = "mobile"))]
        let count = AGENDA.len();
        let mut html = format!(
            r#"<div class="cover"><small>2026년 12월 19일 (토)</small><h1>안녕하세요, 지우 님</h1><p>검토할 서류 2건과 오늘 일정 {count}건이 있습니다.</p></div><div class="grid">"#,
        );
        html += &card("내 차례 결재", 1, entry(0, "entry") + &entry(1, "entry"));
        #[cfg(feature = "mobile")]
        {
            html += &card("오늘 일정", 3, rows);
        }
        html += &card("예산 집행 현황", 4, budget());
        html += "</div>";
        html += &card(
            "최근 공식 기록",
            7,
            (2..5).map(|i| entry(i, "entry")).collect(),
        );
        html
    }
    pub fn main(&self) -> String {
        if self.room_picker() {
            return String::new();
        }
        #[cfg(feature = "mobile")]
        {
            if self.page == crate::mobile::MORE {
                return self.more();
            }
            if self.page == 3
                && let Some(d) = &self.demo_calendar
            {
                return d.phone_month(true);
            }
        }
        if let Some(a) = self.account.live() {
            return a.main(self);
        }
        if self.page == 0 {
            return self.dashboard();
        }
        let title = self
            .list()
            .get(self.sub)
            .copied()
            .unwrap_or(MENU[self.page].1);
        let mut html = format!("<h1>{title}</h1>");
        if !self.tabs().is_empty() {
            html += r#"<div class="tabs">"#;
            for (i, t) in self.tabs().iter().enumerate() {
                html += &format!(
                    r#"<button id="tab-{i}" aria-pressed="{}">{t}</button>"#,
                    self.tab == i
                );
            }
            html += "</div>";
        }
        html += r#"<section class="glass card">"#;
        html += &match self.page {
            1 => [&[0, 1][..], &[6], &[5]][self.tab]
                .iter()
                .map(|&i| entry(i, "entry"))
                .collect(),
            2 => self.room_content(title),
            3 => format!("<h2>12월 19일 토요일</h2>{}", agenda(self.sub)),
            4 if self.sub == 0 => format!("<h2>부서별 예산 집행률</h2>{}", budget()),
            4 if self.sub == 1 || self.sub == 3 => entry(3, "entry"),
            4 => empty("등록된 예시 자료가 없습니다."),
            5 => String::new(), // Mounted independently of editor and room re-renders.
            6 => format!(
                r#"<div class="articles"><span class="tag gold">v0.1 초안</span>{}</div>"#,
                articles(self.sub)
            ),
            7 => EXAMPLES
                .iter()
                .enumerate()
                .filter(|(_, e)| self.sub == 0 || e.kind == title)
                .map(|(i, _)| entry(i, "entry"))
                .collect(),
            _ => String::new(),
        };
        html + "</section>"
    }
    fn room_content(&self, title: &str) -> String {
        match self.tab {
            0 => {
                let body = [
                    "학술제 준비 회의는 오전 10시에 학생회실에서 진행합니다.",
                    "이번 정기 회의록을 확인해 주세요.",
                    "대관료를 장부에 기록했습니다.",
                    "활동 보고 자료를 취합하고 있습니다.",
                    "정산 서류는 22일까지 제출해 주세요.",
                    "단체 경기 물품 목록을 정리했습니다.",
                    "안내물 제작 시안을 등록했습니다.",
                    "오후 2시에 행사장을 점검합니다.",
                ][self.sub];
                format!(
                    r#"<div class="message"><span class="avatar">윤</span><div><b>이서윤</b><small>부학회장 · 오늘 09:10</small><p>{body}</p></div></div>"#
                )
            }
            2 => {
                let rows: String = EXAMPLES
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.team == title && e.kind == "서류")
                    .map(|(i, _)| entry(i, "entry"))
                    .collect();
                if rows.is_empty() {
                    empty("이 방에 등록된 서류가 없습니다.")
                } else {
                    rows
                }
            }
            3 if self.sub == 0 => agenda(0),
            4 if self.sub == 2 => budget(),
            _ => empty("이 방에 등록된 예시 자료가 없습니다."),
        }
    }
    pub fn panel_html(&self) -> String {
        #[cfg(feature = "mobile")]
        if self.page == 3
            && let Some(d) = &self.demo_calendar
        {
            return self.wrap_panel(d.panel());
        }
        let (title, body) = if let Some(a) = self.account.live() {
            a.panel(self)
        } else if let Some(n) = self.selected {
            if let Some(e) = EXAMPLES.get(n) {
                (
                    "기록 상세",
                    format!(
                        r#"<small>{} · {}</small><h3>{}</h3>{}<p>{}</p><strong>{}</strong><hr><small>체험용 자료 · 읽기 전용</small>"#,
                        e.team,
                        e.kind,
                        e.title,
                        tag(e.status),
                        e.body,
                        e.info
                    ),
                )
            } else if let Some((time, name, place, _)) = AGENDA.get(n - EXAMPLES.len()) {
                (
                    "일정 상세",
                    format!("<h3>{name}</h3><p>12월 19일 (토) {time}</p><p>{place}</p>"),
                )
            } else {
                ("도우미", assistant())
            }
        } else if !cfg!(feature = "mobile") && (self.page == 0 || self.page == 5) {
            (
                "오늘 일정",
                format!(
                    r#"{}<button id="jump-3" class="text-button">전체 일정 {}</button>"#,
                    agenda(0),
                    icon("arrow")
                ),
            )
        } else {
            ("도우미", assistant())
        };
        self.wrap_panel((title, body))
    }
    fn wrap_panel(&self, (title, body): (&str, String)) -> String {
        let actions = if cfg!(feature = "mobile")
            && self.account.demo()
            && self.page == 1
            && matches!(self.selected, Some(0 | 1))
        {
            r#"<div class="decision-buttons"><button id="m-demo-reject" disabled>반려</button><button id="m-demo-approve" class="primary" disabled>승인</button></div>"#
        } else {
            ""
        };
        format!(
            r#"<div class="glass card"><div class="row"><h2>{title}</h2><button class="icon" id="hide-panel" aria-label="패널 닫기">{}</button></div>{body}</div>{actions}"#,
            icon("close")
        )
    }
    pub fn select(&mut self, i: usize, event: bool) {
        if self.account.demo() && i < if event { AGENDA.len() } else { EXAMPLES.len() } {
            self.selected = Some(i + if event { EXAMPLES.len() } else { 0 });
            self.panel = true;
        }
    }
    pub fn matches(&self, query: &str) -> String {
        let q = query.trim().to_lowercase();
        let mut out: String = MENU
            .iter()
            .enumerate()
            .filter(|(i, (_, title))| self.account.allows(*i) && title.to_lowercase().contains(&q))
            .map(|(i, (_, title))| {
                format!(r#"<button class="item" id="goto-{i}">{title}</button>"#)
            })
            .collect();
        if let Some(a) = self.account.live() {
            out += &a.search(&q);
        } else {
            for (i, e) in EXAMPLES.iter().enumerate() {
                if [e.title, e.kind, e.team]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&q))
                {
                    out += &entry(i, "hit");
                }
            }
        }
        if out.is_empty() {
            empty("검색 결과가 없습니다.")
        } else {
            out
        }
    }
    pub fn navigate_to(&mut self, page: usize, section: Option<usize>, files: bool) {
        self.navigate(page);
        if self.page != page {
            return;
        }
        if page == 2 {
            self.select_room(section, usize::from(files));
        } else if let Some(i) = section {
            self.sub = i;
        }
    }
    // Never treat the first accessible room as selected while browsing on a phone.
    const NO_ROOM: usize = usize::MAX;
    pub fn select_room(&mut self, room: Option<usize>, tab: usize) {
        if self.page == 2 {
            self.sub = room.unwrap_or(if cfg!(feature = "mobile") {
                Self::NO_ROOM
            } else {
                0
            });
            self.tab = tab;
        }
    }
    pub fn room_picker(&self) -> bool {
        self.page == 2 && self.sub == Self::NO_ROOM
    }
}

fn assistant() -> String {
    format!(
        r#"<div class="assistant">{}<h3>업무 바로가기</h3><p>체험 모드의 예시 서류와 대화는 AI에 보내지 않습니다.</p><button id="quick-records">공식 기록 찾기</button><button id="quick-rules">운영 규율 읽기</button></div>"#,
        icon("ai")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_link_keeps_the_requested_chapter_after_room_navigation() {
        let mut view = View::new(crate::tests::fixture(Role::President, false), false);
        view.navigate_to(2, None, false);
        let Some(chapter) = crate::rules::bylaw(19) else {
            panic!("missing bylaw")
        };
        view.navigate_to(6, Some(chapter), false);
        assert_eq!(view.sub, chapter);
        assert!(view.main().contains(&format!("id=\"ru-{chapter}-19\"")));
    }
    #[test]
    fn demo_pages_and_details_are_navigable() {
        let mut view = View::new(Account::preview(), false);
        assert_eq!(
            view.nav().matches("id=\"page-").count(),
            if cfg!(feature = "mobile") { 5 } else { 7 }
        );
        for i in 0..MENU.len() {
            view.navigate(i);
            assert_eq!(view.page, i);
            assert!(!view.main().is_empty());
            if !view.list().is_empty() {
                assert!(cfg!(feature = "mobile") && i == 4 || !view.side().is_empty());
                for sub in 0..view.list().len() {
                    view.sub = sub;
                    if !cfg!(feature = "mobile") || i != 3 {
                        assert!(view.main().contains(view.list()[sub]));
                    }
                }
            }
        }
        view.navigate(6);
        view.sub = 1;
        assert!(view.main().contains("세칙 제29조"));
        assert!(view.matches("홍보부").contains("겨울 학술제"));
        view.select(0, false);
        assert!(view.panel && view.panel_html().contains("포스터"));
        view.select(0, true);
        assert!(view.panel_html().contains("학생회실"));
        view.navigate(2);
        assert!(view.selected.is_none());
    }

    #[test]
    fn server_session_does_not_inherit_demo_data_or_menus() {
        let account = crate::tests::fixture(Role::Admin, false);
        let mut v = View::new(account, true);
        assert_eq!(
            v.nav().matches("id=\"page-").count(),
            if cfg!(feature = "mobile") { 2 } else { 1 }
        );
        v.navigate(2);
        assert_eq!(v.page, 0);
        assert!(v.side().is_empty() && !v.matches("").contains("학술제"));
        v.select(0, false);
        assert!(v.selected.is_none());
        assert!(v.main().contains("&lt;img") && !v.panel_html().contains("<img"));
        assert!(!v.account.allows(7));
        v.account = crate::tests::fixture(Role::DeptLead, false);
        v.navigate(2);
        assert_eq!(v.page, 2);
        v.select_room(None, 0);
        assert_eq!(v.room_picker(), cfg!(feature = "mobile"));
        assert!(v.side().contains("기획부") && v.account.allows(7));
    }
}

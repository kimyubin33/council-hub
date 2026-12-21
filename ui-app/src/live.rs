//! Signed-in views. No sample content or local role-based room grants.
use crate::view::{Account, MENU, View, empty, icon, plain};
use core_types::{
    RecordId, RecordKind, RoomAccess, RoomKind,
    workspace::{Read, Record, Response, Room, Workspace},
};

const KINDS: [(&str, Option<RecordKind>); 5] = [
    ("전체", None),
    ("서류", Some(RecordKind::Document)),
    ("장부", Some(RecordKind::Ledger)),
    ("회의록", Some(RecordKind::Minutes)),
    ("보고", Some(RecordKind::Report)),
];
const SPINNER: &str = r#"<div class="empty loading" role="status">불러오는 중…</div>"#;

pub struct Live {
    pub hub: serde_json::Value,
    pub calendar: crate::calendar::Desk,
    pub files: crate::files::Desk,
    pub bank: Option<crate::bank::Desk>,
    pub closing: Option<crate::closing::Desk>,
    pub opening: Option<crate::opening::Desk>,
    pub ledger: Option<crate::ledger::Desk>,
    pub budgets: crate::budgets::Desk,
    pub reviews: crate::reviews::Desk,
    pub space: Workspace,
    pub query: String,
    pub pages: Vec<RecordId>,
    pub data: Option<Response>,
    detail: Option<Record>,
    pub pending: Option<Read>,
    error: Option<String>,
}

fn group(kind: RoomKind) -> &'static str {
    match kind {
        RoomKind::Department => "부서",
        RoomKind::Project => "프로젝트",
        _ => "공통",
    }
}
fn grant(room: &Room) -> &'static str {
    if room.access == RoomAccess::Write {
        "작성 권한 있음"
    } else {
        "읽기 전용"
    }
}
fn glyph(r: &Room) -> String {
    icon(match r.kind {
        RoomKind::Finance => "finance",
        RoomKind::Plaza => "rooms",
        RoomKind::Executive => "key",
        RoomKind::Department | RoomKind::Project => "hash",
    })
}
fn record_label(r: &Record) -> String {
    let name = match r.kind {
        RecordKind::Document => "서류",
        RecordKind::Ledger => "장부",
        RecordKind::Minutes => "회의록",
        RecordKind::Report => "보고",
    };
    let status = match r.status.as_str() {
        "InReview" => "검토 중",
        "Approved" => "승인",
        "Rejected" => "반려",
        "Posted" | "Confirmed" => "확정",
        "Scheduled" => "예정",
        "Reported" => "보고 완료",
        _ => "공개",
    };
    format!(
        "{} · {name} · {status} · v{}",
        plain(r.department.as_deref().unwrap_or("학생회")),
        r.version
    )
}

impl Live {
    pub fn new(space: Workspace) -> Self {
        Self {
            calendar: Default::default(),
            hub: serde_json::Value::Null,
            files: Default::default(),
            bank: None,
            closing: None,
            opening: None,
            ledger: None,
            budgets: Default::default(),
            reviews: Default::default(),
            space,
            query: String::new(),
            pages: Vec::new(),
            data: None,
            detail: None,
            pending: None,
            error: None,
        }
    }
    pub fn reset(&mut self) {
        self.calendar = Default::default();
        self.files = Default::default();
        self.bank = None;
        self.closing = None;
        self.opening = None;
        self.ledger = None;
        self.budgets = Default::default();
        self.reviews = Default::default();
        self.query.clear();
        self.pages.clear();
        self.data = None;
        self.detail = None;
        self.pending = None;
        self.error = None;
    }
    pub fn term(&self) -> String {
        self.space
            .current()
            .map_or_else(String::new, |t| plain(&t.name))
    }
    pub fn request(&self, page: usize, sub: usize, tab: usize) -> Option<Read> {
        match page {
            2 => {
                let room_id = self.space.rooms.get(sub)?.id;
                Some(if tab == 1 {
                    Read::Files { room_id }
                } else {
                    Read::Messages { room_id }
                })
            }
            7 => Some(Read::Records {
                q: self.query.clone(),
                kind: KINDS.get(sub)?.1,
                cursor: self.pages.last().copied(),
            }),
            _ => None,
        }
    }
    pub fn start(&mut self, request: Read) {
        if !matches!(request, Read::Record { .. }) {
            self.data = None;
        }
        self.detail = None;
        self.error = None;
        self.pending = Some(request);
    }
    #[cfg(target_arch = "wasm32")]
    pub fn open_record(&self) -> Option<Read> {
        self.detail.as_ref().map(|r| Read::Record { id: r.id })
    }
    pub fn finish(&mut self, result: Result<Response, String>) {
        let Some(request) = self.pending.take() else {
            return;
        };
        match result {
            Ok(response) if response.matches(&request) => match response {
                Response::Record(r) => self.detail = Some(r),
                other => self.data = Some(other),
            },
            Ok(_) => self.error = Some("요청한 자료와 응답이 일치하지 않습니다.".into()),
            Err(s) => self.error = Some(s),
        }
    }
    pub fn side(&self, v: &View) -> String {
        if v.page == 6 {
            return crate::rules::side(&self.hub["rules"], v.sub);
        }
        if v.page == 3 {
            return self.calendar.side();
        }
        if v.page == 7 {
            let mut out = "<h2>기록 종류</h2>".to_string();
            for (i, (kind, _)) in KINDS.iter().enumerate() {
                out += &format!(
                    r#"<button id="kind-{i}" aria-pressed="{}">{}{kind}</button>"#,
                    i == v.sub,
                    icon("paper")
                );
            }
            return out;
        }
        if v.page != 2 {
            return String::new();
        }
        let mut out = String::from("<h2>참여 중인 방</h2>");
        if v.room_picker() && self.space.rooms.is_empty() {
            out += &empty("참여할 수 있는 방이 없습니다.");
        }
        if v.account.allows(7) {
            out += &format!(
                r#"<button id="all-records">{}공식 기록</button>"#,
                icon("records")
            );
        }
        let mut heading = "";
        for (i, r) in self.space.rooms.iter().enumerate() {
            if group(r.kind) != heading {
                heading = group(r.kind);
                out += &format!("<h3>{heading}</h3>");
            }
            let name = plain(&r.name);
            let lock = if r.access == RoomAccess::Read {
                icon("key")
            } else {
                String::new()
            };
            out += &format!(
                r#"<button class="room-link" id="room-{i}" title="{name} · {}" aria-pressed="{}">{}<span>{name}</span>{lock}<b class="ch-count" id="ch-count-{}" hidden></b></button>"#,
                grant(r),
                i == v.sub,
                glyph(r),
                r.id
            );
        }
        out
    }
    fn home(&self, v: &View) -> String {
        let role = v.account.role_label();
        let note = if self.space.profile.read_only {
            "읽기 전용"
        } else {
            "로그인됨"
        };
        let mut out = format!(
            r#"<div class="hb-head"><div><small>{} · {role} · {note}</small><h1>오늘의 현황</h1></div><div>{}<button id="hb-profile">내 설정</button></div></div>
            <div id="hb-data">{}</div><section class="glass card">"#,
            self.term(),
            if v.account.allows(3) {
                r#"<button id="hb-new-top" class="primary">내 할 일</button> "#
            } else if self.space.profile.member.can_read_audit() {
                r#"<button id="hb-audit">감사 로그</button> "#
            } else {
                ""
            },
            crate::hub::dashboard(&self.hub)
        );
        let late = self.space.profile.late_receipts;
        if late > 0 {
            let (id, button) = if self.space.profile.member.role == core_types::Role::DeptLead {
                ("expense-list-open", "지출 결의")
            } else {
                ("rc-queue", "증빙함")
            };
            out += &format!(
                r#"<div class="row expense-warn"><p>미정산 증빙 중 사용 후 3일을 넘겨 등록한 건이 {late}건 있습니다.</p><button id="{id}">{button}</button></div>"#
            );
        }
        if v.account.allows(2) {
            out += &format!(
                r#"<div class="row"><h2>내 방 <span class="total">{}</span></h2><button class="icon" id="reload" title="새로고침" aria-label="새로고침">{}</button></div>"#,
                self.space.rooms.len(),
                icon("refresh")
            );
            if self.space.rooms.is_empty() {
                out += &empty("참여할 수 있는 방이 없습니다.");
            }
            for (i, r) in self.space.rooms.iter().enumerate() {
                out += &format!(
                    r#"<button class="item" id="room-{i}"><span class="tile">{}</span><span class="item-text"><b>{}</b><small>{}</small></span><span class="tag">{}</span>{}</button>"#,
                    glyph(r),
                    plain(&r.name),
                    group(r.kind),
                    grant(r),
                    icon("chevron")
                );
            }
        } else if cfg!(feature = "mobile") {
            out += "<p>운영 설정은 데스크톱에서 확인하세요.</p>";
        } else {
            out += r#"<h2>운영 설정</h2><p>로그인과 세션 정책을 확인하고 학회장단에 변경을 요청합니다.</p>
                <button id="settings-open" class="primary">설정 및 변경 요청</button>"#;
        }
        out + "</section>"
    }
    pub fn main(&self, v: &View) -> String {
        let mut out = match v.page {
            0 => return self.home(v),
            1 => return self.reviews.main(&self.space, v.panel),
            3 => return self.calendar.main(),
            5 => return String::new(), // The wide assistant uses the same dock as room views.
            6 => return crate::rules::page(&self.hub["rules"], v.sub),
            4 => {
                return if let Some(d) = &self.opening {
                    d.main(&self.term())
                } else if let Some(d) = &self.closing {
                    d.main(&self.term())
                } else if let Some(d) = &self.bank {
                    d.main(&self.term())
                } else if let Some(d) = &self.ledger {
                    d.main(&self.term())
                } else {
                    self.budgets.main(&self.term())
                };
            }
            2 => {
                let Some(r) = self.space.rooms.get(v.sub) else {
                    return format!(
                        r#"<h1>방</h1><div class="glass card">{}<button id="reload">새로고침</button></div>"#,
                        empty("참여할 수 있는 방이 없습니다.")
                    );
                };
                format!(
                    r#"<div class="row"><h1>{}</h1><button class="icon" id="reload" aria-label="방 새로고침" title="새로고침">{}</button></div>
                    <div class="tabs council-room"><button id="roomtab-0" aria-pressed="{}">대화</button><button id="roomtab-1" aria-pressed="{}">파일</button>{}{}<span class="tag">{}</span></div>"#,
                    plain(&r.name),
                    icon("refresh"),
                    v.tab == 0,
                    v.tab == 1,
                    if v.account.allows(3)
                        && matches!(
                            r.kind,
                            RoomKind::Plaza | RoomKind::Department | RoomKind::Project
                        )
                    {
                        r#"<button id="cl-room-open">일정</button>"#
                    } else {
                        ""
                    },
                    if self.hub["council"].is_object()
                        || (!self.space.profile.member.archived
                            && !matches!(
                                self.space.profile.member.role,
                                core_types::Role::Admin | core_types::Role::Auditor
                            ))
                    {
                        let extra = if r.kind == RoomKind::Plaza {
                            r#"<button id="hb-c-tab-joint">공동 과제</button><button id="hb-c-tab-report">보고</button>"#
                        } else {
                            ""
                        };
                        format!(r#"<button id="hb-c-room-{}">결정</button>{extra}"#, r.id)
                    } else {
                        String::new()
                    },
                    grant(r)
                )
            }
            7 => format!(
                r#"<h1>공식 기록</h1><form id="record-search" class="record-filter"><div class="field">{}<input id="record-q" type="search" value="{}" maxlength="120" aria-label="기록 제목" placeholder="모든 방의 기록 제목 검색"></div><button id="record-submit" type="submit">검색</button></form>"#,
                icon("search"),
                plain(&self.query)
            ),
            _ => {
                return format!(
                    r#"<h1>{}</h1><section class="glass card">{}<button id="profile">내 계정</button></section>"#,
                    MENU[v.page].1,
                    empty("이 화면의 업무 데이터는 아직 연결되지 않았습니다.")
                );
            }
        };
        if v.page == 2 && v.tab == 1 {
            return out + &self.files.main();
        }
        if v.page == 2 && v.tab == 0 {
            return out + &crate::chat::main(self.space.rooms[v.sub].access == RoomAccess::Write);
        }
        out += r#"<section class="glass card live-content">"#;
        if let Some(message) = &self.error {
            out += &format!(
                r#"<p role="alert">{}</p><button id="retry-read">목록 다시 불러오기</button>"#,
                plain(message)
            );
        }
        out+=&match &self.data {
            Some(Response::Messages{messages}) if messages.is_empty()=>empty("아직 대화가 없습니다."),
            Some(Response::Messages{messages})=>messages.iter().rev().map(|m|{
                let author=if m.created_by==self.space.profile.member.user_id {"나".into()}else{format!("구성원 · {}",&m.created_by.to_string()[28..])};
                let edited=if m.version>1 {" · 수정됨"}else{""};
                format!(r#"<article class="chat-line"><small>{author}{edited}</small><p>{}</p></article>"#,plain(&m.body))
            }).collect(),
            Some(Response::Files{files}) if files.is_empty()=>empty("등록된 파일이 없습니다."),
            Some(Response::Files{files})=>files.iter().map(|f|format!(r#"<div class="file-line">{}<span>{}</span></div>"#,icon("paper"),plain(&f.name))).collect(),
            Some(Response::Records{records,next_cursor})=>{
                let mut rows:String=records.iter().enumerate().map(|(i,r)|
                    format!(r#"<button id="document-{i}" class="item"><span class="tile">{}</span><span class="item-text"><b>{}</b><small>{}</small></span>{}</button>"#,icon("paper"),plain(&r.title),record_label(r),icon("chevron"))
                ).collect();
                if records.is_empty(){rows+=&empty("조건에 맞는 공식 기록이 없습니다.");}
                if !self.pages.is_empty(){rows+=r#"<button id="previous">이전</button>"#;}
                if next_cursor.is_some(){rows+=r#"<button id="next">다음</button>"#;}
                rows
            }
            _ if self.pending.is_some()=>SPINNER.to_string(),
            _=>String::new(),
        };
        out + "</section>"
    }
    pub fn panel(&self, v: &View) -> (&'static str, String) {
        if v.page == 6 {
            return ("규율 안내", crate::rules::panel(&self.hub["rules"]));
        }
        if v.page == 3 {
            return self.calendar.panel();
        }
        if v.page == 2 && v.tab == 0 {
            return ("답글",r#"<div id="ch-thread"><p>메시지의 답글을 누르면 이곳에서 대화를 이어 볼 수 있습니다.</p></div>"#.into());
        }
        if v.page == 2 && v.tab == 1 {
            return ("파일 정보", self.files.panel());
        }
        if v.page == 4 {
            if let Some(d) = &self.ledger {
                return ("전표 상세", d.panel());
            }
            return ("항목별 집행 내역", self.budgets.panel());
        }
        if v.page == 1 {
            return self.reviews.panel(&self.space);
        }
        if let Some(r) = &self.detail {
            let mut body = format!(
                r#"<small>{}</small><h3>{}</h3><p class="record-body">{}</p>"#,
                record_label(r),
                plain(&r.title),
                plain(r.body.as_deref().unwrap_or(""))
            );
            if r.actions.iter().any(|s| s == "open_room")
                && let Some(i) = self
                    .space
                    .rooms
                    .iter()
                    .position(|room| Some(room.id) == r.room_id)
            {
                body += &format!(r#"<button id="origin-{i}">방 열기</button>"#);
            }
            return ("기록 상세", body);
        }
        if matches!(self.pending, Some(Read::Record { .. })) {
            return ("기록 상세", SPINNER.to_string());
        }
        let mut body = format!(
            "<small>{}</small><h3>{}</h3>",
            self.term(),
            v.account.role_label()
        );
        if v.page == 2
            && let Some(room) = self.space.rooms.get(v.sub)
        {
            body += &format!("<hr><b>{}</b><p>{}</p>", plain(&room.name), grant(room));
            body += "<p>파일 탭에서 이 방의 파일과 버전 기록을 확인하세요. 대화는 최근 50건까지 볼 수 있습니다.</p>";
        }
        if v.account.allows(7) {
            body += "<hr><p>공식 기록에서 다른 부서의 공개 서류, 장부, 회의록, 보고도 읽을 수 있습니다.</p>";
        }
        body += r#"<button id="show-account">내 계정 · 임기</button>"#;
        ("내 권한", body)
    }
    pub fn search(&self, q: &str) -> String {
        self.space.rooms.iter().enumerate().filter(|(_,r)|r.name.to_lowercase().contains(q))
            .map(|(i,r)|format!(r#"<button class="item" id="found-{i}">{}<span class="item-text">{}</span></button>"#,glyph(r),plain(&r.name))).collect()
    }
}

impl View {
    pub fn account_body(&self) -> String {
        let mut body = format!("<h3>{}</h3>", self.account.role_label());
        if let Account::Server(a) = &self.account {
            body += "<p>열람할 임기를 선택하세요.</p>";
            for (i, t) in a.space.terms.iter().enumerate() {
                let active = t.term_id == a.space.profile.member.term_id;
                let status = if t.archived { " · 이전 임기" } else { "" };
                body += &format!(
                    r#"<button class="item" id="term-{i}" aria-pressed="{active}"><span class="item-text"><b>{}</b><small>{}{status}</small></span>{}</button>"#,
                    plain(&t.name),
                    t.role.label(),
                    if active {
                        icon("check")
                    } else {
                        icon("chevron")
                    }
                );
            }
            let member = a.space.profile.member;
            body += r#"<button id="hb-personal">내 설정 · 기기</button> "#;
            if member.can_read_audit() {
                body += r#"<button id="hb-log">감사 로그</button> "#;
            }
            if !cfg!(feature = "mobile")
                && !member.archived
                && matches!(
                    member.role,
                    core_types::Role::President
                        | core_types::Role::VicePresident
                        | core_types::Role::Admin
                        | core_types::Role::Auditor
                )
            {
                body += r#"<button id="settings-account">운영 설정</button> "#;
            }
            body += r#"<button id="refresh-account">새로고침</button> "#;
        } else if cfg!(feature = "mobile") {
            body += "<p>2026학년도 2학기 · 체험용 자료</p>";
        } else {
            body += r#"<p>2026학년도 2학기</p><div class="hb-dialog nt-sample"><h3>알림 미리보기</h3>
                <select id="nt-kind" aria-label="미리 볼 알림"><option value="requested">결재 요청</option><option value="deadline">할 일 기한 임박</option><option value="approved">최종 통과</option></select>
                <div class="hb-times"><label><input type="checkbox" id="hb-mascot" checked> 알림 캐릭터</label><label><input type="checkbox" id="hb-reduced"> 동작 줄이기</label></div>
                <button id="nt-preview">알림 미리보기</button><small id="nt-note" role="status"></small></div>"#;
        }
        let text = if self.account.demo() {
            "체험 종료"
        } else {
            "로그아웃"
        };
        body + &format!(r#"<button id="logout">{}{text}</button>"#, icon("logout"))
    }
    pub fn search_body(&self) -> String {
        let hint = if self.account.demo() {
            "메뉴, 기록 제목, 부서 검색"
        } else {
            "서류, 파일, 대화, 일정, 증빙 · @이름 · #부서"
        };
        format!(
            r#"<div class="field">{}<input type="search" id="query" aria-label="검색어" placeholder="{hint}"></div><div id="results">{}</div>"#,
            icon("search"),
            self.matches("")
        )
    }
}

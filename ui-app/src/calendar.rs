//! Month and agenda views use Korean civil dates, regardless of device time zone.
use crate::{
    meeting::{esc, raw, rows},
    view::{icon, plain},
};
use serde_json::{Value, json};
use std::collections::HashSet;
use time::{Date, OffsetDateTime};
#[cfg(feature = "mobile")]
mod phone;
pub const DAY: i64 = 86400;
pub const KST: i64 = 32400;
pub fn midnight(t: i64) -> i64 {
    (t + KST).div_euclid(DAY) * DAY - KST
}
pub fn date(t: i64) -> Date {
    OffsetDateTime::from_unix_timestamp(t + KST)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .date()
}
pub fn time(t: i64) -> String {
    let m = (t + KST).rem_euclid(DAY) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}
pub fn month(t: i64) -> String {
    let d = date(t);
    format!("{:04}-{:02}", d.year(), d.month() as u8)
}
pub fn first(t: i64) -> i64 {
    midnight(t) - i64::from(date(t).day() - 1) * DAY
}
fn stamp(t: i64) -> String {
    let d = date(t);
    format!("{}월 {}일", d.month() as u8, d.day())
}
fn checked(on: bool) -> &'static str {
    if on { " checked" } else { "" }
}
fn option(s: &str, title: &str, on: bool) -> String {
    format!(
        r#"<option value="{}"{}>{}</option>"#,
        plain(s),
        if on { " selected" } else { "" },
        plain(title)
    )
}
fn at(v: &Value, k: &str) -> i64 {
    v[k].as_i64().unwrap_or_default()
}
fn repeat(s: &str) -> &'static str {
    match s {
        "weekly" => "매주",
        "biweekly" => "격주",
        "monthly" => "매월",
        _ => "반복 없음",
    }
}
#[derive(Default, Clone)]
pub struct Slot {
    pub data: Value,
    pub cal: String,
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub all: bool,
}
impl Slot {
    pub fn locked(&self) -> bool {
        self.cal == "deadline"
    }
    pub fn movable(&self) -> bool {
        self.data["editable"] == true && !self.locked()
    }
    pub fn spans(&self, d: i64) -> bool {
        self.start < d + DAY && self.end > d
    }
    fn when(&self) -> String {
        let a = midnight(self.start);
        let b = midnight(self.end - 1);
        if self.all {
            if a == b {
                "종일".into()
            } else {
                format!("{} – {}", stamp(a), stamp(b))
            }
        } else if self.locked() {
            time(self.start)
        } else if a == b {
            format!("{} – {}", time(self.start), time(self.end))
        } else {
            format!(
                "{} {} – {} {}",
                stamp(a),
                time(self.start),
                stamp(self.end),
                time(self.end)
            )
        }
    }
}
#[derive(Default)]
pub struct Desk {
    pub today: i64,
    pub day: i64,
    pub list: bool,
    pub hidden: HashSet<String>,
    pub only: Option<String>,
    pub data: Value,
    pub slots: Vec<Slot>,
    pub selected: Option<usize>,
    pub draft: Option<Value>,
    pub quick: Option<i64>,
    pub loading: bool,
    pub error: String,
    pub find: Option<(Value, i64)>,
}
impl Desk {
    pub fn set(&mut self, data: Value) {
        self.slots.clear();
        for e in rows(&data["events"]) {
            let d = &e["details"];
            for t in rows(&e["starts"]).iter().filter_map(Value::as_i64) {
                self.slots.push(Slot {
                    data: e.clone(),
                    cal: e["room_id"].as_str().unwrap_or("personal").to_owned(),
                    start: t,
                    end: t + at(d, "end") - at(d, "start"),
                    title: raw(&d["title"]).into(),
                    all: d["all_day"] == true,
                });
            }
        }
        for e in rows(&data["deadlines"]) {
            let t = at(e, "start");
            self.slots.push(Slot {
                data: e.clone(),
                cal: "deadline".into(),
                start: t,
                end: t + if e["all_day"] == true { DAY } else { 60 },
                all: e["all_day"] == true,
                title: format!("{} · {}", raw(&e["label"]), raw(&e["title"])),
            });
        }
        self.slots
            .sort_by_key(|s| (s.start, !s.all, s.title.clone()));
        self.data = data;
        self.selected = None;
        if let Some(cal) = self.only.take() {
            self.hidden = self
                .calendars()
                .into_iter()
                .filter(|(id, _, _)| id != &cal)
                .map(|(id, _, _)| id)
                .collect()
        }
        if let Some((id, t)) = self.find.take() {
            self.selected = self
                .slots
                .iter()
                .position(|e| e.data["id"] == id && e.start == t);
            if let Some(i) = self.selected {
                self.hidden.remove(&self.slots[i].cal);
            }
        }
    }
    pub fn calendars(&self) -> Vec<(String, String, usize)> {
        let mut c = vec![];
        for (i, r) in rows(&self.data["rooms"]).iter().enumerate() {
            c.push((
                raw(&r["id"]).to_owned(),
                if r["kind"] == "plaza" {
                    "전체 일정".into()
                } else {
                    raw(&r["name"]).to_owned()
                },
                if r["kind"] == "plaza" {
                    0
                } else {
                    1 + i.saturating_sub(1) % 5
                },
            ));
        }
        c.push(("personal".into(), "내 일정".into(), 6));
        c.push(("deadline".into(), "마감".into(), 7));
        c
    }
    pub fn new_event(&self, day: i64, end: i64, all: bool) -> Value {
        let room = if self.hidden.contains("personal") {
            self.calendars()
                .into_iter()
                .find(|(id, _, _)| !self.hidden.contains(id) && id != "deadline")
                .map(|c| c.0)
                .unwrap_or_default()
        } else {
            String::new()
        };
        json!({"room_id":if room=="personal"||room.is_empty(){None}else{Some(room)},"details":{"title":"","start":day+if all{0}else{9*3600},"end":end+if all{DAY}else{10*3600},"all_day":all,"repeat":"none"}})
    }
    fn color(&self, cal: &str) -> (String, usize) {
        self.calendars()
            .into_iter()
            .find(|(i, _, _)| i == cal)
            .map(|(_, n, c)| (plain(&n), c))
            .unwrap_or_default()
    }
    pub fn side(&self) -> String {
        let mut s = String::from(r#"<h2>내 캘린더</h2><div class="cl-checks">"#);
        for (i, (id, n, c)) in self.calendars().iter().enumerate() {
            let on = !self.hidden.contains(id);
            s += &format!(
                r#"<button class="cl-c{c}" id="cl-filter-{i}" aria-pressed="{on}"><i>{}</i><span>{}</span></button>"#,
                if on { "✓" } else { "" },
                plain(n)
            );
        }
        s += r#"</div><hr><button id="cl-ics">"#;
        s += &icon("calendar");
        s += "내보내기 · 구독</button>";
        s += r#"<button id="cl-refresh">"#;
        s += &icon("refresh");
        s += "일정 새로고침</button>";
        s += r#"<button id="hb-side">내 할 일</button>"#;
        s += r#"<p class="cl-hint">한국 시간 기준<br>날짜를 누르면 빠른 추가<br>여러 날을 끌면 기간 선택</p>"#;
        s
    }
    fn day_slots(&self, day: i64) -> Vec<(usize, &Slot)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| !self.hidden.contains(&s.cal) && s.spans(day))
            .collect()
    }
    fn button(&self, i: usize, day: i64, group: &str) -> String {
        let e = &self.slots[i];
        let (name, c) = self.color(&e.cal);
        let title = plain(&e.title);
        let when = e.when();
        let clock = if e.all {
            String::new()
        } else if e.start < day {
            "↳".into()
        } else {
            time(e.start)
        };
        let extra = if group == "grid" {
            format!("<time>{clock}</time>")
        } else {
            format!("<time>{when}</time>")
        };
        let sub = if group == "list" {
            format!("<small>{name}</small>")
        } else {
            String::new()
        };
        format!(
            r#"<button class="cl-chip cl-c{c}" id="cl-item-{i}-{group}-{day}" data-slot="{i}" draggable="{}" title="{name} · {when} · {title}">{}{extra}<span>{title}</span>{sub}</button>"#,
            e.movable() && !cfg!(feature = "mobile"),
            if e.locked() {
                icon("key")
            } else {
                String::new()
            }
        )
    }
    fn grid(&self) -> String {
        let mut s = String::from(r#"<div class="cl-grid">"#);
        for name in ["일", "월", "화", "수", "목", "금", "토"] {
            s += &format!(r#"<div class="cl-week">{name}</div>"#)
        }
        let start = first(self.day);
        let base = start - i64::from(date(start).weekday().number_days_from_sunday()) * DAY;
        let next = first(start + 32 * DAY);
        let count = ((next - base) / DAY + 6) / 7 * 7;
        for n in 0..count {
            let d = base + n * DAY;
            let events = self.day_slots(d);
            let label = stamp(d);
            let classes = format!(
                "{} {} {} {}",
                if d == self.today { "cl-today" } else { "" },
                if d < start || d >= next {
                    "cl-muted"
                } else {
                    ""
                },
                if d == self.day { "cl-chosen" } else { "" },
                if n % 7 > 3 { "cl-right" } else { "" }
            );
            s += &format!(
                r#"<div class="cl-day {classes}" data-day="{d}"><button class="cl-add-day" id="cl-day-{d}" aria-label="{label} 일정 추가"><span>{}</span></button>"#,
                date(d).day()
            );
            for (i, _) in events.iter().take(3) {
                s += &self.button(*i, d, "grid")
            }
            if events.len() > 3 {
                s += &format!(
                    r#"<button class="cl-more" id="cl-more-{d}">+{}개</button>"#,
                    events.len() - 3
                )
            }
            if self.quick == Some(d)
                && let Some(v) = &self.draft
            {
                s += &format!(
                    r#"<div class="cl-quick {}"><div class="row"><h2>{label} 일정</h2><button id="cl-cancel" class="icon" aria-label="닫기">{}</button></div>{}</div>"#,
                    if n >= count - 14 { "cl-up" } else { "" },
                    icon("close"),
                    self.form(v, true)
                );
            }
            s += "</div>";
        }
        s + "</div>"
    }
    fn agenda(&self) -> String {
        let mut s = String::from(r#"<div class="cl-agenda">"#);
        let mut day = first(self.day);
        let mut count = 0;
        while day < first(first(self.day) + 32 * DAY) {
            let events = self.day_slots(day);
            if !events.is_empty() {
                s += &format!(
                    "<h3>{} · {}</h3>",
                    stamp(day),
                    ["일", "월", "화", "수", "목", "금", "토"]
                        [date(day).weekday().number_days_from_sunday() as usize]
                );
                for (i, _) in events {
                    count += 1;
                    s += &self.button(i, day, "list")
                }
            }
            day += DAY;
        }
        if count == 0 {
            s += r#"<p class="empty">선택한 달력에 이번 달 일정이 없습니다.</p>"#
        }
        s + "</div>"
    }
    pub fn main(&self) -> String {
        #[cfg(feature = "mobile")]
        if !self.list {
            return self.phone_month(false);
        }
        let d = date(self.day);
        let mut html = format!(
            r#"<section class="cl-main"><header><h1>{}년 {}월</h1><div class="cl-arrows"><button id="cl-prev" aria-label="이전 달">‹</button><button id="cl-next" aria-label="다음 달">›</button></div><button id="cl-today">오늘</button><div class="cl-modes"><button id="cl-month" aria-pressed="{}">월</button><button id="cl-list" aria-pressed="{}">목록</button></div><button id="cl-new" class="primary">＋ 일정 추가</button></header>"#,
            d.year(),
            d.month() as u8,
            !self.list,
            self.list
        );
        if !self.error.is_empty() && self.data.is_null() {
            html += r#"<button id="cl-retry">다시 시도</button>"#
        } else if self.loading || self.data.is_null() {
            html += "<p class=\"empty\">일정을 불러오는 중입니다.</p>"
        } else if self.list {
            html += &self.agenda()
        } else {
            html += &self.grid()
        }
        html + &format!(
            r#"<div role="status" id="cl-status">{}</div></section>"#,
            plain(&self.error)
        )
    }
    pub fn members(&self, room: &str, attending: &Value) -> String {
        let mut s = String::new();
        if let Some(r) = rows(&self.data["rooms"]).iter().find(|r| r["id"] == room) {
            for p in rows(&r["members"]) {
                s += &format!(
                    r#"<label class="cl-tick"><input type="checkbox" id="cl-who-{}"{}>{}</label>"#,
                    esc(&p["id"]),
                    checked(rows(attending).contains(&p["id"])),
                    esc(&p["name"])
                );
            }
        }
        if s.is_empty() {
            s += "<small>개인 일정은 본인만 볼 수 있습니다.</small>"
        }
        s
    }
    fn form(&self, v: &Value, quick: bool) -> String {
        let d = &v["details"];
        let start = at(d, "start");
        let end = at(d, "end");
        let all = d["all_day"] == true;
        let room = v["room_id"].as_str().unwrap_or("personal");
        let mut s = format!(
            r#"<div class="cl-form"><label>제목<input id="cl-title" maxlength="140" value="{}" placeholder="일정 제목을 입력하세요"></label><label class="cl-tick"><input type="checkbox" id="cl-all"{}>종일</label>"#,
            esc(&d["title"]),
            checked(all)
        );
        for (k, title, t) in [
            ("start", "시작", start),
            ("end", "종료", end - if all { DAY } else { 0 }),
        ] {
            if quick && k == "end" {
                continue;
            }
            let kind = if quick { "hidden" } else { "date" };
            s += &format!(
                r#"<label class="cl-range">{title}<input id="cl-{k}" type="{kind}" value="{}"><input aria-label="{title} 시간" id="cl-{k}-time" type="time" value="{}"{}></label>"#,
                date(t),
                if all {
                    if k == "start" {
                        "09:00".into()
                    } else {
                        "10:00".into()
                    }
                } else {
                    time(t)
                },
                if all { " hidden" } else { "" }
            );
        }
        if !quick {
            s += r#"<div class="cl-pair">"#
        }
        s += "<label>달력<select id=\"cl-room\">";
        for (id, name, _) in self.calendars() {
            if id != "deadline" {
                s += &option(&id, &name, room == id)
            }
        }
        s += "</select></label>";
        if !quick {
            s += &format!(
                r#"<label>종류<select id="cl-kind">{}{}</select></label></div>"#,
                option("event", "행사", d["meeting"] != true),
                option("meeting", "회의", d["meeting"] == true)
            );
            s += &format!(
                r#"<label>장소<input id="cl-location" maxlength="180" value="{}"></label><label>설명<textarea id="cl-desc" rows="2" maxlength="3000">{}</textarea></label><div class="cl-pair"><label>반복<select id="cl-repeat">"#,
                esc(&d["location"]),
                esc(&d["description"])
            );
            for k in ["none", "weekly", "biweekly", "monthly"] {
                s += &option(k, repeat(k), d["repeat"] == k)
            }
            s += "</select></label><label>알림<select id=\"cl-alarm\">";
            for (k, name) in [
                (0, "없음"),
                (10, "10분 전"),
                (60, "1시간 전"),
                (1440, "하루 전"),
            ] {
                s += &option(&k.to_string(), name, at(d, "reminder") == k)
            }
            s += &format!(
                r#"</select></label></div><details><summary>참석자 선택</summary><div id="cl-members">{}</div></details><label>연결할 서류<select id="cl-doc"><option value="">연결 안 함</option>"#,
                self.members(room, &d["attendees"])
            );
            for doc in rows(&self.data["documents"]) {
                s += &option(
                    raw(&doc["id"]),
                    &format!("{} · v{}", raw(&doc["title"]), doc["version"]),
                    d["record_id"] == doc["id"],
                )
            }
            s += "</select></label>";
            if !v["id"].is_null() && d["repeat"] != "none" {
                s += "<small>수정한 날짜와 시간은 반복 일정 전체에 적용됩니다.</small>"
            }
        }
        s += r#"<div role="alert" id="cl-error"></div><div class="cl-actions">"#;
        if quick {
            s += r#"<button id="cl-expand">자세히</button>"#
        } else {
            s += r#"<button id="cl-cancel">취소</button>"#
        }
        s + r#"<button id="cl-save" class="primary">저장</button></div></div>"#
    }
    pub fn panel(&self) -> (&'static str, String) {
        if self.quick.is_none()
            && let Some(v) = &self.draft
        {
            return (
                if v["id"].is_null() {
                    "일정 추가"
                } else {
                    "일정 수정"
                },
                self.form(v, false),
            );
        }
        if let Some(e) = self.selected.and_then(|i| self.slots.get(i)) {
            let (name, c) = self.color(&e.cal);
            let mut s = format!(
                r#"<div class="cl-detail cl-c{c}"><small>{name}</small><h3>{}</h3><b>{} · {}</b>"#,
                plain(&e.title),
                stamp(e.start),
                e.when()
            );
            if e.locked() {
                s += if e.data["weekly"] == true {
                    r#"<p>학생회 주기 설정에서 자동으로 생성된 일정입니다.</p><button id="hb-weekly-calendar" class="primary">정기 회의·주간 점검 열기</button>"#
                } else if !e.data["expense_id"].is_null() {
                    r#"<p>지출 내역에서 계산한 마감입니다. 증빙과 정산이 진행되면 갱신됩니다.</p><button id="cl-expense" class="primary">정산과 증빙 열기</button>"#
                } else if !e.data["document_id"].is_null() {
                    r#"<p>결재 요청 후 3일 이내에 승인 또는 반려해야 합니다.</p><button id="cl-source" class="primary">관련 서류 열기</button>"#
                } else if e.data["label"] == "할 일" || e.data["label"] == "부담당" {
                    r#"<p>직접 등록한 업무입니다.</p><button id="hb-deadline" class="primary">할 일 보기</button>"#
                } else {
                    r#"<p>확정한 회의록에서 가져온 담당 업무입니다.</p><button id="cl-minutes" class="primary">회의록 열기</button>"#
                }
            } else {
                let d = &e.data["details"];
                s += &format!(
                    "<p>{} · {} · {} 등록</p>",
                    if d["meeting"] == true {
                        "회의"
                    } else {
                        "행사"
                    },
                    repeat(raw(&d["repeat"])),
                    esc(&e.data["author"])
                );
                for (title, k) in [("장소", "location"), ("설명", "description")] {
                    if !raw(&d[k]).is_empty() {
                        s += &format!("<small>{title}</small><p>{}</p>", esc(&d[k]))
                    }
                }
                if !d["reminder"].is_null() {
                    s += &format!("<p>알림 · {}분 전</p>", d["reminder"])
                }
                let names = rows(&self.data["rooms"])
                    .iter()
                    .filter(|r| r["id"] == e.cal)
                    .flat_map(|r| rows(&r["members"]))
                    .filter(|p| rows(&d["attendees"]).contains(&p["id"]))
                    .map(|p| esc(&p["name"]))
                    .collect::<Vec<_>>();
                if !names.is_empty() {
                    s += &format!("<small>참석자</small><p>{}</p>", names.join(", "))
                }
                if !d["record_id"].is_null() {
                    s += r#"<button id="cl-doc-open">연결 서류 열기</button>"#
                }
                if e.movable() {
                    s += r#"<div class="cl-actions"><button id="cl-edit" class="primary">수정</button><button id="cl-remove">삭제</button></div>"#
                }
            }
            return ("일정 상세", s + "</div>");
        }
        let mut s = format!(r#"<div class="cl-byday"><h3>{}</h3>"#, stamp(self.day));
        for (i, _) in self.day_slots(self.day) {
            s += &self.button(i, self.day, "side")
        }
        (
            "하루 일정",
            s + r#"<button id="cl-day-add" class="primary">＋ 일정 추가</button></div>"#,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_filters_and_escapes_events() {
        let today = midnight(1_800_000_000);
        let mut desk = Desk {
            day: today,
            today,
            only: Some("personal".into()),
            ..Default::default()
        };
        let mut event = desk.new_event(today, today, false);
        event["details"]["title"] = json!("<행사>");
        event["starts"] = json!([today + 9 * 3600]);
        desk.set(json!({"events":[event],"deadlines":[{"title":"월말","start":today,"label":"마감","all_day":true}]}));
        assert_eq!(desk.day_slots(today).len(), 1);
        assert!(desk.main().contains("&lt;행사&gt;"));
        desk.hidden.clear();
        assert_eq!(desk.day_slots(today).len(), 2);
        assert!(!desk.slots[0].movable());
        assert!(desk.day_slots(today + DAY).is_empty());
    }
    #[test]
    fn date_range_includes_last_day_and_skips_next_midnight() {
        let mut d = Desk::default();
        let day = midnight(1_800_000_000);
        let mut e = d.new_event(day, day + 2 * DAY, true);
        e["starts"] = json!([day]);
        d.set(json!({"events":[e]}));
        assert!(d.slots[0].spans(day + 2 * DAY));
        assert!(!d.slots[0].spans(day + 3 * DAY));
        assert_eq!(month(-KST), "1970-01");
        assert_eq!(time(-KST), "00:00");
    }
}

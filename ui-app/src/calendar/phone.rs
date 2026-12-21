use super::*;

impl Desk {
    pub fn preview_today(&self) -> (usize, String) {
        let slots = self.day_slots(self.today);
        let rows=slots.iter().map(|(i,s)| format!(
            r#"<button id="m-event-{i}" class="event"><time>{}</time><span><b>{}</b><small>{}</small></span></button>"#,
            if s.all {"종일".to_owned()} else {time(s.start)}, plain(&s.title),esc(&s.data["details"]["location"])
        )).collect();
        (slots.len(), rows)
    }
    pub fn phone_month(&self, preview: bool) -> String {
        let d = date(self.day);
        let mut out = format!(
            r#"<section class="cl-main m-calendar"><header><h1>{}년 {}월</h1><div class="cl-arrows"><button id="cl-prev" aria-label="이전 달">‹</button><button id="cl-next" aria-label="다음 달">›</button></div><button id="cl-today">오늘</button></header>"#,
            d.year(),
            d.month() as u8
        );
        if self.loading || self.data.is_null() {
            out += if self.error.is_empty() {
                r#"<p role="status">일정을 불러오는 중입니다.</p>"#
            } else {
                r#"<button id="cl-retry">다시 시도</button>"#
            };
        } else {
            out += r#"<div class="m-days glass">"#;
            let weekdays = ["일", "월", "화", "수", "목", "금", "토"];
            for name in weekdays {
                out += &format!(r#"<span>{name}</span>"#);
            }
            let start = first(self.day);
            let end = first(start + 32 * DAY);
            for _ in 0..date(start).weekday().number_days_from_sunday() {
                out += "<span></span>";
            }
            let mut t = start;
            while t < end {
                let has = self
                    .slots
                    .iter()
                    .any(|s| s.spans(t) && !self.hidden.contains(&s.cal));
                let state = if has { " · 일정 있음" } else { "" };
                let dot = if has { "<i></i>" } else { "" };
                let current = if t == self.today {
                    r#" aria-current="date""#
                } else {
                    ""
                };
                out += &format!(
                    r#"<button id="cl-day-{t}" aria-label="{}{state}" aria-pressed="{}"{current}>{}{dot}</button>"#,
                    stamp(t),
                    self.day == t,
                    date(t).day()
                );
                t += DAY;
            }
            let slots = self.day_slots(self.day);
            out += &format!(
                r#"</div><div class="m-agenda"><h2>{} {}요일 <span class="total">{}건</span></h2>"#,
                stamp(self.day),
                weekdays[d.weekday().number_days_from_sunday() as usize],
                slots.len()
            );
            if slots.is_empty() {
                out += "<p>이날은 등록된 일정이 없습니다.</p>";
            }
            for (i, _) in slots {
                out += &self.button(i, self.day, "list");
            }
            out += "</div>";
            if !preview {
                out += r#"<details class="m-filters"><summary>표시할 달력</summary>"#;
                for (i, (id, name, c)) in self.calendars().into_iter().enumerate() {
                    let on = !self.hidden.contains(&id);
                    out += &format!(
                        r#"<button id="cl-filter-{i}" class="cl-c{c}" aria-pressed="{on}">{}{}</button>"#,
                        if on { "✓ " } else { "" },
                        plain(&name)
                    );
                }
                out += "</details>";
            }
            out += r#"<button class="primary" id="cl-new" aria-label="일정 추가">＋</button>"#;
        }
        out + &format!(
            r#"<div role="status" id="cl-status">{}</div></section>"#,
            plain(&self.error)
        )
    }

    // The demo calendar lives only until the user exits the walkthrough.
    pub fn preview_add(&mut self, mut event: Value) {
        let start = at(&event["details"], "start");
        event["author"] = json!("한지우");
        event["starts"] = json!([start]);
        let mut data = self.data.take();
        if let Some(events) = data["events"].as_array_mut() {
            events.push(event);
        }
        self.day = midnight(start);
        self.set(data);
    }
}

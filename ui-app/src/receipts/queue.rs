use super::*;

#[derive(Deserialize)]
pub struct Queue {
    pub receipts: Vec<Item>,
    binders: Vec<Binder>,
    inspections: Vec<Inspection>,
    can_check: bool,
    can_inspect: bool,
    pub(super) rotate: bool,
}
#[derive(Deserialize)]
struct Binder {
    id: String,
    semester: u8,
    volume: i32,
    location: String,
}
#[derive(Deserialize)]
struct Inspection {
    id: String,
    receipt_id: ReceiptId,
    date: String,
    matched: Option<bool>,
    note: Option<String>,
}

impl Queue {
    pub fn render(&self, tab: usize) -> String {
        let mut out = String::from(r#"<div class="row rc-tools"><div class="tabs">"#);
        for (i, name) in ["원본 확인 대기", "확인 완료", "불일치", "분실"]
            .iter()
            .enumerate()
        {
            let n = self.receipts.iter().filter(|r| r.tab() == i).count();
            out += &format!(
                r#"<button id="rc-tab-{i}" aria-pressed="{}">{name} {n}</button>"#,
                tab == i
            );
        }
        out += r#"</div><div><button id="rc-tab-4">증빙철 관리</button> <button id="rc-tab-5">표본 점검</button></div></div>"#;
        if tab == 4 {
            return out + &self.binders();
        }
        if tab == 5 {
            return out + &self.inspections();
        }
        let mut count = 0;
        for r in self.receipts.iter().filter(|r| r.tab() == tab) {
            let label = if r.settlement.as_deref() == Some("Posted") {
                "장부 반영 완료"
            } else if r.ready {
                "확정 대기"
            } else {
                r.label()
            };
            out += &format!(
                r#"<button class="rc-line" id="rc-view-{}">
                <span><b>{}</b><small>{}</small></span><span>{} · {}<small>{}</small></span>
                <b>{}</b><span class="tag">{label}</span></button>"#,
                r.id,
                plain(&r.number),
                plain(&r.spent_on),
                plain(&r.department),
                plain(&r.title),
                plain(&r.vendor),
                won(&r.amount)
            );
            count += 1;
        }
        if count == 0 {
            out += &empty("이 분류에 해당하는 증빙이 없습니다.")
        }
        out
    }
    fn binders(&self) -> String {
        let mut out = String::from("<h3>증빙철 관리</h3>");
        if self.can_check {
            out += binder_form()
        }
        for (i, b) in self.binders.iter().enumerate() {
            let rows = self.index(b);
            let range = match (rows.first(), rows.last()) {
                (Some(a), Some(z)) => format!("{} ~ {}", plain(&a.number), plain(&z.number)),
                _ => "등록된 증빙 없음".into(),
            };
            out += &format!(
                r#"<article><div><b>{}학기 {}권 · {}</b><small>{range}</small></div><span>{}건</span>
                <button id="rc-print-{i}">표지·색인 출력</button></article>"#,
                b.semester,
                b.volume,
                plain(&b.location),
                rows.len()
            )
        }
        out
    }
    fn index(&self, b: &Binder) -> Vec<&Item> {
        self.receipts
            .iter()
            .rev()
            .filter(|r| r.binder_id.as_ref() == Some(&b.id))
            .collect()
    }
    pub fn print(&self, i: usize) -> Option<String> {
        let b = self.binders.get(i)?;
        let mut out = format!(
            r#"<div id="rc-index"><h1>학생회 지출 증빙철 · {}학기 {}권</h1>
            <p>보관 위치　{}</p><table><thead><tr><th>증빙 번호</th><th>사용일</th><th>상호</th><th>결의 내역</th><th>금액</th></tr></thead><tbody>"#,
            b.semester,
            b.volume,
            plain(&b.location)
        );
        for r in self.index(b) {
            out += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                plain(&r.number),
                plain(&r.spent_on),
                plain(&r.vendor),
                plain(&r.title),
                won(&r.amount)
            )
        }
        Some(
            out + r#"</tbody></table></div><footer><button id="rc-tab-4">목록으로</button><button id="rc-paper" class="primary">인쇄</button></footer>"#,
        )
    }
    fn inspections(&self) -> String {
        let mut out = "<h3>표본 점검</h3>".to_owned();
        if self.can_inspect {
            let available = self
                .receipts
                .iter()
                .filter(|r| {
                    r.binder_id.is_some()
                        && !self
                            .inspections
                            .iter()
                            .any(|i| i.receipt_id == r.id && i.matched.is_none())
                })
                .count();
            out += &format!(
                r#"<div class="rc-inline"><label>확인된 원본 {available}건 중<input type="number" id="rc-count" min="1" max="{available}" value="1"></label><button id="rc-sample" {}>무작위 추출</button></div>"#,
                if available == 0 { "disabled" } else { "" }
            )
        }
        if self.inspections.is_empty() {
            out += &empty("추출된 표본이 없습니다.")
        }
        for i in &self.inspections {
            let Some(r) = self.receipts.iter().find(|r| r.id == i.receipt_id) else {
                continue;
            };
            let id = plain(&i.id);
            out += &format!(
                r#"<article><div><b>{}　{}　{}</b><small>{} 추출 · {}</small></div>"#,
                plain(&r.number),
                plain(&r.vendor),
                won(&r.amount),
                plain(&i.date),
                r.place()
            );
            if let Some(m) = i.matched {
                out += &format!(
                    "<p>{}　{}</p>",
                    if m { "일치" } else { "불일치" },
                    plain(i.note.as_deref().unwrap_or(""))
                )
            } else if self.can_inspect {
                out += &format!(
                    r#"<div class="rc-inline"><input maxlength="500" id="rc-note-{id}" aria-label="점검 메모" placeholder="불일치 시 사유 필수">
                    <button id="rc-fail-{id}">불일치</button><button id="rc-pass-{id}">일치</button></div>"#
                )
            } else {
                out += "점검 대기"
            }
            out += "</article>"
        }
        out
    }
}

fn binder_form() -> &'static str {
    r#"<details class="rc-binder"><summary>＋ 새 증빙철 추가</summary><div class="rc-inline">
    <label>학기<select id="rc-semester"><option value="1">1학기</option><option value="2">2학기</option></select></label>
    <label>권 번호<input id="rc-volume" type="number" min="1" value="1"></label>
    <label>보관 위치<input id="rc-location" maxlength="160" placeholder="학생회실 2단"></label>
    <button id="rc-bind">추가</button></div></details>"#
}
impl Item {
    pub fn tab(&self) -> usize {
        match self.status.as_str() {
            "Confirmed" => 1,
            "Mismatch" => 2,
            "Lost" | "LossPending" => 3,
            _ => 0,
        }
    }
}
pub fn comparison(q: &Queue, r: &Item) -> String {
    let mut out = format!(
        r#"<div class="row"><button id="rc-back">← 증빙함</button><span>{}</span></div>
        <div class="rc-split"><div id="rc-preview"></div><div><small>{} · {}</small><h2>{}</h2>
        <p>{} · {}</p><strong>{}</strong>
        <p>사용일　{}<br>상호　{}<br>결의 금액　{}</p>{}
        <p class="rc-hash">SHA-256　{}</p>"#,
        r.label(),
        plain(&r.department),
        plain(&r.line),
        plain(&r.title),
        plain(&r.number),
        if r.electronic {
            "전자 원본 · 출력물 대조"
        } else {
            "종이 원본 대조"
        },
        won(&r.amount),
        plain(&r.spent_on),
        plain(&r.vendor),
        won(&r.approved),
        r.warnings(),
        plain(&r.hash)
    );
    if r.binder_id.is_some() {
        out += &format!(r#"<p class="expense-check">보관 위치　{}</p>"#, r.place())
    }
    if r.mine {
        out += "<p>다른 총무부장이 확인해야 합니다.</p>"
    } else if q.can_check && r.status == "Submitted" {
        if q.rotate {
            let next = r.alternate.as_deref().map_or_else(
                || {
                    "지출 당사자를 제외하면 다음 순번이 없습니다. 학회장단에 알려 주세요."
                        .to_owned()
                },
                |name| format!("다음 순번은 {} 님입니다.", plain(name)),
            );
            out += &format!(
                r#"<p class="expense-warn">원본을 두 번 연속 확인했습니다. {next} (세칙 제10조)</p>"#
            )
        } else {
            out +=
                r#"<label>보관 위치<select id="rc-binder"><option value="">증빙철 선택</option>"#;
            for b in &q.binders {
                out += &format!(
                    r#"<option value="{}">{}학기 {}권 · {}</option>"#,
                    plain(&b.id),
                    b.semester,
                    b.volume,
                    plain(&b.location)
                )
            }
            out += "</select></label>";
            out += binder_form();
            out += r#"<label>불일치 사유<input id="rc-mismatch-reason" maxlength="500" placeholder="실물과 다를 때만 입력"></label>
                <footer><button id="rc-mismatch">불일치</button><button id="rc-confirm" class="primary">원본 확인</button></footer>"#;
        }
    } else if r.status == "Pending" {
        out += "<p>지출자가 원본을 제출한 뒤 대조할 수 있습니다.</p>"
    }
    if let Some(value) = &r.actual {
        out += &format!(
            "<p>정산 요청액　{}　{}</p>",
            won(value),
            plain(r.variance.as_deref().unwrap_or(""))
        );
    }
    if r.settlement.as_deref() == Some("Posted") {
        out += r#"<p class="expense-check">장부 반영 완료</p>"#
    } else if r.ready && r.status != "Mismatch" && q.can_check && !r.mine {
        out += r#"<footer><button id="rc-finalize" class="primary">정산 확정 및 장부 반영</button></footer>"#
    }
    out + "</div></div>"
}

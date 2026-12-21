//! Render evidence without interpreting any filename, OCR value or reason as markup.
use crate::view::{empty, plain};
use core_types::{ExpenseId, Money, ReceiptId};
use serde::Deserialize;
#[cfg(feature = "mobile")]
pub mod photo;
mod queue;
pub use queue::{Queue, comparison};
#[cfg(test)]
mod tests;

#[derive(Deserialize)]
pub struct Item {
    pub id: ReceiptId,
    pub expense_id: ExpenseId,
    pub number: String,
    pub status: String,
    pub mine: bool,
    alternate: Option<String>,
    pub electronic: bool,
    pub duplicate: bool,
    pub late: bool,
    pub delivered: bool,
    pub vendor: String,
    pub spent_on: String,
    pub amount: String,
    pub filename: String,
    pub hash: String,
    pub title: String,
    pub department: String,
    pub line: String,
    pub approved: String,
    pub actual: Option<String>,
    pub variance: Option<String>,
    pub reason: Option<String>,
    pub loss_reason: Option<String>,
    pub binder_id: Option<String>,
    pub location: Option<String>,
    pub semester: Option<u8>,
    pub volume: Option<i32>,
    pub settlement: Option<String>,
    pub ready: bool,
}
fn won(value: &str) -> Money {
    value.parse().unwrap_or(Money::ZERO)
}
impl Item {
    fn label(&self) -> &'static str {
        match self.status.as_str() {
            "Confirmed" => "원본 확인",
            "Submitted" => "대조 대기",
            "Mismatch" => "불일치",
            "Excluded" => "등록 취소",
            "Lost" => "분실 승인",
            "LossPending" => "분실 결재 중",
            _ => "제출 전",
        }
    }
    fn warnings(&self) -> String {
        let mut html = String::new();
        if self.duplicate {
            html += r#"<span class="tag gold">중복 의심 · 파일 또는 결제 정보 일치</span>"#
        }
        if self.late {
            html += r#"<span class="tag gold">3일 초과 등록</span>"#
        }
        for (label, note) in [
            (
                if self.status == "Excluded" {
                    "제외 사유"
                } else {
                    "불일치 사유"
                },
                &self.reason,
            ),
            ("분실 사유서 반려", &self.loss_reason),
        ] {
            if let Some(note) = note {
                html += &format!(r#"<p class="expense-warn">{label} · {}</p>"#, plain(note))
            }
        }
        html
    }
    fn place(&self) -> String {
        if let (Some(s), Some(v), Some(l)) = (self.semester, self.volume, &self.location) {
            format!("{s}학기 {v}권 · {}", plain(l))
        } else {
            String::new()
        }
    }
}
#[derive(Deserialize)]
pub struct Settlement {
    pub id: ExpenseId,
    title: String,
    department: String,
    line: String,
    semester: u8,
    purpose: String,
    planned_on: String,
    payment: core_accounting::expense::Payment,
    pub approved: String,
    actual: Option<String>,
    reason: Option<String>,
    rejection: Option<String>,
    status: Option<String>,
    can_submit: bool,
    pub receipts: Vec<Item>,
}
pub fn delta(approved: &str, actual: &str) -> String {
    let Ok(value) = actual.parse::<Money>() else {
        return "실제 금액을 확인하세요.".into();
    };
    let diff = value.won() - won(approved).won();
    if diff == 0 {
        return "결의 금액과 일치합니다.".into();
    }
    let amount = Money::new(diff.abs()).unwrap_or(Money::ZERO);
    if diff > 0 {
        format!("{amount} 초과 · 사유와 추가 공동 결재 필요")
    } else {
        format!("{amount} 절감 · 차액 사유 필요")
    }
}
impl Settlement {
    pub fn render(&self) -> String {
        let status = self.status.as_deref().unwrap_or("");
        let editable = self.can_submit && matches!(status, "" | "Returned");
        let active: Vec<_> = self
            .receipts
            .iter()
            .filter(|r| !matches!(r.status.as_str(), "Mismatch" | "Excluded"))
            .collect();
        let delivery =
            !active.is_empty() && active.iter().all(|r| r.delivered || r.status == "Lost");
        let confirmed = delivery
            && active
                .iter()
                .all(|r| matches!(r.status.as_str(), "Confirmed" | "Lost"));
        let mut html = String::from(r#"<ol class="rc-steps">"#);
        for (name, done) in [
            ("촬영 등록", !active.is_empty()),
            ("원본 제출", delivery),
            ("원본 확인", confirmed),
            ("확정", status == "Posted"),
        ] {
            let (mark, flag) = if done { ("✓", "done") } else { ("○", "") };
            html += &format!(r#"<li class="{flag}">{mark}　{name}</li>"#)
        }
        html += &format!(
            r#"</ol><div class="rc-grid"><aside><small>승인된 지출 결의 · {}학기</small>
            <h2>{}</h2><p>{} · {}</p><p>{}</p><p>예정일　{}<br>지급 방식　{}</p>
            <small>결의 금액</small><strong>{}</strong></aside><div><div class="row"><h3>실제 사용 내역</h3>"#,
            self.semester,
            plain(&self.title),
            plain(&self.department),
            plain(&self.line),
            plain(&self.purpose),
            plain(&self.planned_on),
            self.payment.label(),
            won(&self.approved)
        );
        if editable {
            html += r#"<button id="rc-add">＋ 영수증 추가</button>"#
        }
        html += "</div>";
        if self.receipts.is_empty() {
            html += &empty("원본 사진 또는 전자 영수증을 추가하세요.")
        }
        for r in &self.receipts {
            let id = r.id;
            html += &format!(
                r#"<div class="rc-card"><div class="row"><strong>{}</strong><span class="tag">{}</span></div>
                <p>{}　{}　<b>{}</b></p>{}<small>{}</small>"#,
                plain(&r.number),
                r.label(),
                plain(&r.spent_on),
                plain(&r.vendor),
                won(&r.amount),
                r.warnings(),
                r.place()
            );
            if self.can_submit && r.status == "Pending" {
                let paper = if r.electronic {
                    "전자 영수증을 출력한 뒤, 출력물"
                } else {
                    "종이 원본"
                };
                html += &format!(
                    r#"<p>{paper}에 위 번호를 적어 총무부에 전달하세요.</p>
                <div class="rc-inline"><input id="rc-no-{id}" aria-label="종이에 적은 증빙 번호" placeholder="종이에 적은 번호" maxlength="24">
                <button id="rc-deliver-{id}">원본 제출 완료</button></div>"#
                );
            }
            html +=
                &format!(r#"<button class="text-button" id="rc-source-{id}">원본 파일</button>"#);
            if editable && r.status == "Pending" {
                html += &format!(
                    r#"<button class="text-button" id="rc-exclude-{id}">잘못 등록한 증빙 제외</button>"#
                );
            }
            if self.can_submit && matches!(r.status.as_str(), "Pending" | "Submitted") {
                html += &format!(
                    r#"<button class="text-button" id="rc-loss-{id}">분실 사유서 작성</button>"#
                );
            }
            html += "</div>";
        }
        if status == "Returned" {
            html += &format!(
                r#"<p class="expense-warn">정산이 반려되었습니다. {} 불일치 건은 합계에서 제외됩니다. 증빙을 보완해 다시 제출하세요.</p>"#,
                plain(self.rejection.as_deref().unwrap_or(""))
            );
        }
        let sum = active
            .iter()
            .try_fold(Money::ZERO, |n, r| n.checked_add(won(&r.amount)))
            .unwrap_or(Money::ZERO);
        if editable && !active.is_empty() {
            html += &format!(
                r#"<label>실제 지출액(원) · 증빙 합계 {sum}<input id="rc-actual" inputmode="numeric" maxlength="30" value="{}"></label>
                <p id="rc-delta" aria-live="polite">{}</p>
                <label>차액 사유<input id="rc-reason" maxlength="500" placeholder="결의 금액과 다를 때 필수"></label>
                <footer><button class="primary" id="rc-settle">정산 제출</button></footer>"#,
                sum.won(),
                delta(&self.approved, &sum.won().to_string())
            )
        } else if !editable && let Some(actual) = &self.actual {
            let label = match status {
                "Posted" => "장부 반영 완료",
                "InReview" => "초과분 공동 결재 중",
                "Returned" => "반려",
                _ if confirmed => "총무부 확정 대기",
                _ => "정산 제출 완료",
            };
            html += &format!(
                r#"<div class="expense-band">{label}<b>{}</b></div><p>{}</p>"#,
                won(actual),
                plain(self.reason.as_deref().unwrap_or(""))
            );
        }
        html + "</div></div>"
    }
}
pub fn upload_form() -> String {
    format!(
        r#"<div class="row"><button id="rc-back">← 정산 내역</button><small>사진 또는 전자 원본 · 최대 100MB</small></div>
<div class="rc-split"><div><label id="rc-drop">영수증을 여기에 놓거나 파일을 선택하세요.
<input id="rc-file" type="file" accept=".png,.jpeg,.jpg,.pdf"></label>
<div id="rc-preview"></div></div><div>
<label>증빙 종류<select id="rc-kind"><option value="photo">종이 영수증 촬영본</option><option value="electronic">전자 원본 · 출력물 제출 필수</option></select></label>
<p id="rc-ocr" aria-live="polite">사진에서 읽은 값은 노란색으로 표시됩니다.</p>
{REVIEW_FIELDS}
<footer><button class="primary" id="rc-upload">검토한 영수증 등록</button></footer></div></div>"#
    )
}
pub const REVIEW_FIELDS: &str = r#"<label>사용일<input id="rc-date" type="date" min="0001-01-01" max="9999-12-31"></label>
<label>상호<input id="rc-vendor" maxlength="160"></label>
<label>금액(원)<input id="rc-amount" inputmode="numeric" maxlength="30"></label>
<div id="rc-quality"><label><input type="checkbox" id="rc-corners"> 네 모서리가 모두 보입니다.</label>
<label><input type="checkbox" id="rc-sharp"> 글자가 선명하게 보입니다.</label></div>
<label><input type="checkbox" id="rc-verified"> 날짜·상호·금액을 원본과 대조했습니다.</label>"#;
pub fn suggestions(lines: &[String]) -> [String; 3] {
    let mut out: [String; 3] = Default::default();
    for line in lines {
        let compact = line.replace([' ', ','], "");
        let mut parts = line
            .split(|ch: char| !ch.is_ascii_digit())
            .filter(|v| !v.is_empty());
        if out[0].is_empty()
            && let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next())
            && y.len() == 4
            && m.len() <= 2
            && d.len() <= 2
        {
            let date = format!("{y}-{m:0>2}-{d:0>2}");
            if core_accounting::expense::planned_date(&date).is_some() {
                out[0] = date
            }
        }
        if let Some((_, v)) = line.split_once("상호") {
            out[1] = v
                .trim_start_matches([' ', ':', '명', '：'])
                .trim()
                .to_owned();
        } else if out[1].is_empty()
            && line.chars().all(|c| c.is_alphabetic() || c == ' ')
            && !compact.contains("영수증")
            && (2..=40).contains(&compact.chars().count())
        {
            out[1] = line.trim().to_owned();
        }
        if ["합계", "결제금액", "총액", "승인금액"]
            .iter()
            .any(|k| compact.contains(k))
            && let Some(value) = compact
                .rsplit(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
            && won(value) != Money::ZERO
        {
            out[2] = value.to_owned()
        }
    }
    out
}

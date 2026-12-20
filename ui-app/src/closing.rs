use crate::{
    ledger::grouped,
    view::{empty, plain},
};
use core_accounting::expense::planned_date;
use core_types::DocumentId;
use serde::Deserialize;

#[derive(Default)]
pub struct Desk {
    pub index: Option<Index>,
    pub report: Option<Report>,
    pub period: Option<(String, String)>,
    pub error: Option<String>,
    pub busy: bool,
    pub reason: String,
    #[cfg(target_arch = "wasm32")]
    pub retry: Option<serde_json::Value>,
}
#[derive(Deserialize)]
pub struct Index {
    pub checks: Checks,
    pub pending: Option<DocumentId>,
    pub closed: bool,
    pub can_request: bool,
    pub can_download: bool,
    pub history: Vec<Archive>,
    start: String,
    end: String,
}
#[derive(Deserialize)]
pub struct Archive {
    pub id: DocumentId,
    pub month: String,
    seq: String,
    hash: String,
    created: String,
    size: u64,
    digest: String,
}
#[derive(Deserialize)]
pub struct Checks {
    pub month: String,
    pub advances: usize,
    pending: usize,
    first: Option<String>,
    seq: String,
    bank: Option<Bank>,
    income: String,
    expense: String,
    receipts: usize,
    losses: usize,
}
#[derive(Deserialize)]
struct Bank {
    difference: String,
    pending: usize,
    ready: bool,
}
#[derive(Deserialize)]
pub struct Report {
    pub from: String,
    pub to: String,
    income: String,
    expense: String,
    net: String,
    entries: usize,
    lines: Vec<Line>,
    receipts: Vec<Receipt>,
}
#[derive(Deserialize)]
struct Line {
    department: String,
    semester: u8,
    name: String,
    budget: String,
    spent: String,
    balance: String,
}
#[derive(Deserialize)]
struct Receipt {
    number: String,
    day: String,
    seq: String,
    amount: String,
    lost: bool,
    binder: String,
}

fn won(value: &str) -> String {
    value
        .parse()
        .map(|n| format!("{}원", grouped(n)))
        .unwrap_or_else(|_| "확인 필요".into())
}
fn summary(income: &str, expense: &str, third: &str, value: &str) -> String {
    format!(
        r#"<div class="cl-metrics"><div>수입<strong>{}</strong></div><div>지출<strong>{}</strong></div><div>{third}<strong>{value}</strong></div></div>"#,
        won(income),
        won(expense)
    )
}
impl Index {
    pub fn period(&self) -> Option<(String, String)> {
        let start = planned_date(&format!("{}-01", self.checks.month))?;
        let end = start.replace_day(start.month().length(start.year())).ok()?;
        Some((
            start.max(planned_date(&self.start)?).to_string(),
            end.min(planned_date(&self.end)?).to_string(),
        ))
    }
    pub fn ready(&self) -> bool {
        let c = &self.checks;
        self.can_request
            && !self.closed
            && self.pending.is_none()
            && c.pending == 0
            && c.first.is_none()
            && c.bank.as_ref().is_some_and(|b| b.ready)
    }
    fn checklist(&self, reason: &str) -> String {
        let c = &self.checks;
        let mut html = format!(
            r#"<div class="cl-form"><label>대상 월<input id="cl-month" type="month" value="{}" min="{}" max="{}"></label><button id="cl-check">월 조회</button></div>
           <article class="glass"><div class="row"><h3>{} 점검표</h3>{}</div>{}"#,
            plain(&c.month),
            plain(self.start.get(..7).unwrap_or("")),
            plain(self.end.get(..7).unwrap_or("")),
            plain(&c.month),
            if self.closed {
                r#"<span class="tag green">마감 완료</span>"#
            } else if self.pending.is_some() {
                r#"<span class="tag">공동 결재 중</span>"#
            } else {
                ""
            },
            summary(
                &c.income,
                &c.expense,
                "결산 증빙",
                &format!("{}건", c.receipts)
            )
        );
        if !self.closed {
            let mut item = |name: &str, ok: bool, desc: String| {
                let (class, mark) = if ok {
                    ("green", "충족")
                } else {
                    ("", "확인 필요")
                };
                html += &format!(
                    r#"<div class="cl-item"><span class="tag {class}">{mark}</span><div><b>{name}</b><small>{desc}</small></div></div>"#
                );
            };
            item(
                "지출 원본 확인",
                c.pending == 0,
                format!(
                    "확인 또는 기장 필요 {}건 · 원본 분실 공동 승인 {}건",
                    c.pending, c.losses
                ),
            );
            item(
                "통장 대조",
                c.bank.as_ref().is_some_and(|b| b.ready),
                c.bank.as_ref().map_or_else(
                    || "이달 통장 내역이 없습니다.".into(),
                    |b| format!("차이 {} · 미처리 {}건", won(&b.difference), b.pending),
                ),
            );
            item(
                "미정산 선지급",
                c.advances == 0 || !reason.is_empty() || self.pending.is_some(),
                if c.advances == 0 {
                    "해당 없음".into()
                } else {
                    format!("{}건 · 마감 요청서에 사유 기록 필요", c.advances)
                },
            );
            item(
                "장부 무결성",
                c.first.is_none(),
                c.first.as_ref().map_or_else(
                    || format!("전체 전표 {}건 검증 완료", plain(&c.seq)),
                    |n| format!("{}번 전표부터 확인 필요", plain(n)),
                ),
            );
            if self.pending.is_some() {
                html += "<p>결재가 끝나기 전에 장부나 대조 결과가 바뀌면 반려 후 다시 요청해야 합니다.</p>";
            } else if self.can_request {
                if c.advances > 0 {
                    html += &format!(
                        r#"<label>미정산 사유<input id="cl-reason" maxlength="500" value="{}" placeholder="미정산 사유와 정산 예정일을 입력하세요"></label>"#,
                        plain(reason)
                    );
                }
                html += &format!(
                    r#"<footer><small>공동 승인 후 해당 월의 기록이 잠깁니다.</small><button class="primary" id="cl-request" {}>마감 요청</button></footer>"#,
                    if self.ready() { "" } else { "disabled" }
                );
            } else {
                html += "<p>마감 요청은 결재를 대행하지 않는 총무부장이 할 수 있습니다.</p>";
            }
        } else {
            html += "<p>이달의 장부와 통장 대조는 잠겨 있습니다. 정정은 열린 달에 역분개로 기록하세요.</p>";
        }
        html += "</article><h3>월별 마감 기록</h3>";
        if self.history.is_empty() {
            html += &empty("아직 마감한 달이 없습니다.")
        }
        for a in &self.history {
            let action = if self.can_download {
                format!(
                    r#"<button id="cl-zip-{}">보존용 ZIP · {} KB</button>"#,
                    a.id,
                    a.size.div_ceil(1024)
                )
            } else {
                String::new()
            };
            html += &format!(
                r#"<article class="glass"><div class="row"><h3>{} <small>{} 마감</small></h3>{action}</div><details><summary>봉인 정보 · 전표 {}번까지</summary><p>장부 마지막 해시</p><code>{}</code><p>ZIP 파일 SHA-256</p><code>{}</code></details></article>"#,
                plain(&a.month),
                plain(&a.created),
                plain(&a.seq),
                plain(&a.hash),
                plain(&a.digest)
            );
        }
        html
    }
}

impl Desk {
    pub fn main(&self, term: &str) -> String {
        let mut h = format!(
            r#"<section id="cl" aria-busy="{}"><header class="row"><div><small>{term} · 회계</small><h1>마감·결산</h1></div>
         <div class="budget-actions"><button id="cl-back">예산</button><button id="cl-bank">통장 대조</button><button id="cl-refresh">새로고침</button></div></header>"#,
            self.busy
        );
        if let Some(msg) = &self.error {
            h += &format!(r#"<p class="cl-error" role="alert">{}</p>"#, plain(msg))
        }
        if self.busy {
            return h + &empty("회계 자료를 확인하고 있습니다.") + "</section>";
        }
        let Some(idx) = &self.index else {
            return h + "</section>";
        };
        let period = self.period.is_some();
        h += &format!(
            r#"<div class="tabs"><button id="cl-list" aria-pressed="{}">월 마감</button><button id="cl-report" aria-pressed="{period}">기간별 결산</button></div>"#,
            !period
        );
        if let Some((from, to)) = &self.period {
            h += &format!(
                r#"<div class="cl-form"><label>시작일<input id="cl-from" type="date" min="{0}" max="{1}" value="{2}"></label><label>종료일<input id="cl-to" type="date" min="{0}" max="{1}" value="{3}"></label><button class="primary" id="cl-preview">미리보기</button></div>"#,
                plain(&idx.start),
                plain(&idx.end),
                plain(from),
                plain(to)
            );
            if let Some(report) = &self.report {
                h += &report.html()
            } else {
                h += &empty("기간을 선택한 뒤 미리보기를 누르세요.")
            }
        } else {
            h += &idx.checklist(&self.reason)
        }
        h + "</section>"
    }
}
impl Report {
    fn html(&self) -> String {
        let mut h = format!(
            r#"<article class="glass"><div class="row"><h3>{} ~ {}</h3><small>전표 {}건</small></div>{}
            <div class="budget-actions"><button id="cl-pdf">결산서 PDF</button><button id="cl-xlsx">엑셀</button><button id="cl-public">공개용 요약 PDF</button></div>
            <p>공개용 요약에는 기간별 합계와 건수만 표시합니다.</p></article>
            <h3>예산 대비 집행표</h3><small>잔액은 현재 승인 예산에서 종료일까지의 누적 집행액을 뺀 금액입니다.</small>"#,
            plain(&self.from),
            plain(&self.to),
            self.entries,
            summary(&self.income, &self.expense, "순증감", &won(&self.net))
        );
        if self.lines.is_empty() {
            h += &empty("승인된 예산이 없습니다.")
        } else {
            h += r#"<div class="glass cl-table"><table><thead><tr><th>학기 · 부서 / 항목</th><th>승인 예산</th><th>기간 집행</th><th>잔액</th></tr></thead><tbody>"#;
            for l in &self.lines {
                h += &format!(
                    "<tr><td>{}학기 · {}<small>{}</small></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    l.semester,
                    plain(&l.department),
                    plain(&l.name),
                    won(&l.budget),
                    won(&l.spent),
                    won(&l.balance)
                )
            }
            h += "</tbody></table></div>";
        }
        h += &format!(
            "<h3>증빙 목록 · {}건</h3><small>원전표의 증빙을 한 번씩 표시합니다. 역분개가 있으면 지출 합계와 다를 수 있습니다.</small>",
            self.receipts.len()
        );
        if self.receipts.is_empty() {
            return h + &empty("이 기간에 기장한 증빙이 없습니다.");
        }
        h += r#"<div class="glass cl-table"><table><thead><tr><th>증빙 번호 / 사용일</th><th>전표</th><th>금액</th><th>원본 보관 위치</th></tr></thead><tbody>"#;
        for r in &self.receipts {
            h += &format!(
                "<tr><td>{}<small>{}</small></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                plain(&r.number),
                plain(&r.day),
                plain(&r.seq),
                won(&r.amount),
                if r.lost {
                    "분실 · 공동 승인".into()
                } else {
                    plain(&r.binder)
                }
            );
        }
        h + "</tbody></table></div>"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn month_uses_term_limits_and_only_authorized_ready_can_submit() -> Result<(), serde_json::Error>
    {
        let mut i: Index = serde_json::from_value(
            json!({"start":"2020-02-10","end":"2020-04-11","history":[],
            "closed":false,"can_download":false,"can_request":true,"checks":{"month":"2020-02","advances":0,"pending":0,
            "seq":"2","bank":{"difference":"0","pending":0,"ready":true},"income":"400000","expense":"12000","receipts":1,"losses":0}}),
        )?;
        assert_eq!(i.period(), Some(("2020-02-10".into(), "2020-02-29".into())));
        assert!(i.ready());
        i.checks.first = Some("2".into());
        assert!(!i.ready());
        i.checks.first = None;
        i.can_request = false;
        assert!(!i.ready());
        let d = Desk {
            index: Some(i),
            ..Desk::default()
        };
        let h = d.main("기획부");
        assert!(h.contains("400,000원") && !h.contains("cl-request"));
        Ok(())
    }
    #[test]
    fn report_escapes_text_and_marks_loss() -> Result<(), serde_json::Error> {
        let r: Report = serde_json::from_value(
            json!({"from":"2020-01-01","to":"2020-02-29","income":"0","expense":"12000","net":"-12000","entries":1,
          "lines":[{"department":"<img>","name":"도서","semester":1,"budget":"30000","spent":"12000","balance":"18000"}],
          "receipts":[{"day":"2020-02-10","number":"123","seq":"1","lost":true,"amount":"12000","binder":""}]}),
        )?;
        let h = r.html();
        assert!(h.contains("&lt;img&gt;") && !h.contains("<img>"));
        assert!(h.contains("분실 · 공동 승인") && h.contains("18,000원"));
        Ok(())
    }
}

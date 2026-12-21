//! The finance page uses only the selected term's server-authorized snapshot.
mod editor;
#[cfg(test)]
mod tests;
use crate::view::{empty, icon, plain};
use core_types::{BudgetLineId, DepartmentId, Money};
pub use editor::Form;
use serde::{Deserialize, Deserializer};

fn decimal<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    String::deserialize(d)?
        .parse()
        .map_err(serde::de::Error::custom)
}

#[derive(Deserialize)]
struct Balance {
    #[serde(deserialize_with = "decimal")]
    allocated: i64,
    #[serde(deserialize_with = "decimal")]
    spent: i64,
    #[serde(deserialize_with = "decimal")]
    reserved: i64,
    #[serde(deserialize_with = "decimal")]
    remaining: i64,
}

#[derive(Deserialize)]
pub struct Line {
    pub id: BudgetLineId,
    department_id: DepartmentId,
    department: String,
    name: String,
    #[serde(flatten)]
    balance: Balance,
}

#[derive(Deserialize)]
pub struct Entry {
    date: String,
    description: String,
    seq: Option<String>,
    #[serde(default)]
    reversal: bool,
    #[serde(deserialize_with = "decimal")]
    amount: i64,
}

#[derive(Deserialize)]
pub struct Period {
    pub semester: usize,
    revision: i32,
    pending: bool,
    #[serde(flatten)]
    balance: Balance,
    pub lines: Vec<Line>,
}
#[derive(Deserialize)]
struct Department {
    id: DepartmentId,
    name: String,
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub semester: usize,
    periods: [Period; 2],
    own_only: bool,
    can_propose: bool,
    #[serde(default)]
    can_view_evidence: bool,
    departments: Vec<Department>,
}

#[derive(Default)]
pub struct Desk {
    pub data: Option<Snapshot>,
    pub semester: usize,
    pub selected: Option<usize>,
    pub entries: Option<Vec<Entry>>,
    pub error: bool,
    pub submitted: bool,
    pub form: Option<Form>,
    #[cfg(target_arch = "wasm32")]
    pub sending: bool,
}

fn won(n: i64) -> String {
    match Money::new(n.saturating_abs()) {
        Ok(m) if n < 0 => format!("−{m}"),
        Ok(m) => m.to_string(),
        Err(_) => "—".into(),
    }
}
impl Balance {
    fn rate(&self) -> (i128, &'static str) {
        let rate = if self.allocated > 0 {
            i128::from(self.spent) * 100 / i128::from(self.allocated)
        } else {
            0
        };
        (
            rate,
            match rate {
                100.. => "full",
                80.. => "warn",
                _ => "normal",
            },
        )
    }
    fn cards(&self) -> String {
        [
            ("총예산", self.allocated),
            ("집행액", self.spent),
            ("결의 중", self.reserved),
            ("잔액", self.remaining),
        ]
        .into_iter()
        .map(|(k, v)| format!("<div><dt>{k}</dt><dd>{}</dd></div>", won(v)))
        .collect()
    }
}

impl Line {
    fn row(&self, index: usize, selected: bool) -> String {
        let b = &self.balance;
        let (rate, color) = b.rate();
        format!(
            r#"<button class="budget-grid" id="budget-line-{index}" aria-pressed="{selected}">
            <b>{}</b><span>{}</span><span>{}</span><span>{}</span><strong>{}</strong>
            <span class="budget-rate {color}"><progress aria-label="집행률" value="{rate}" max="100"></progress>{rate}%</span></button>"#,
            plain(&self.name),
            won(b.allocated),
            won(b.spent),
            won(b.reserved),
            won(b.remaining)
        )
    }
}

impl Period {
    fn groups(&self, selected: Option<usize>) -> String {
        if self.lines.is_empty() {
            return format!(
                r#"<div class="glass card">{}</div>"#,
                empty(if self.pending {
                    "예산안을 검토하고 있습니다. 공동 결재가 끝나면 배정액이 표시됩니다."
                } else {
                    "이 학기에 확정된 예산 항목이 없습니다."
                })
            );
        }
        let mut html = String::new();
        let mut index = 0;
        for group in self
            .lines
            .chunk_by(|a, b| a.department_id == b.department_id)
        {
            let total: i64 = group.iter().map(|l| l.balance.allocated).sum();
            html += &format!(
                r#"<details open class="glass budget-group"><summary><b>{}</b><small>{}개 항목</small><strong>{}</strong></summary>
                <div class="budget-scroll"><div class="budget-grid budget-head"><span>항목</span><span>배정액</span><span>집행액</span><span>결의 중</span><span>잔액</span><span>집행률</span></div>"#,
                plain(&group[0].department),
                group.len(),
                won(total)
            );
            for row in group {
                html += &row.row(index, selected == Some(index));
                index += 1;
            }
            html += "</div></details>";
        }
        html
    }
}

impl Desk {
    pub fn period(&self) -> Option<&Period> {
        self.data
            .as_ref()?
            .periods
            .iter()
            .find(|p| p.semester == self.semester)
    }
    pub fn main(&self, term: &str) -> String {
        let (Some(data), Some(p)) = (&self.data, self.period()) else {
            if self.error {
                return r#"<h1>예산</h1><div class="empty" role="alert">예산을 불러오지 못했습니다.<button id="budget-refresh">다시 시도</button></div>"#.into();
            }
            return r#"<h1>예산</h1><div class="empty" role="status">예산을 불러오는 중…</div>"#
                .into();
        };
        let scope = if data.own_only {
            "소속 부서"
        } else {
            "전체 부서"
        };
        let status = if p.revision == 0 {
            "미편성".to_owned()
        } else {
            format!("{}차 확정", p.revision)
        };
        let management = if cfg!(feature = "mobile") {
            ""
        } else {
            r#"<button id="lg-open">장부</button><button id="bk-open">통장 대조</button><button id="cl-open">마감·결산</button><button id="expense-list-open">지출 결의</button>"#
        };
        let evidence = if data.can_view_evidence && !cfg!(feature = "mobile") {
            r#"<button id="rc-queue">증빙함</button>"#
        } else {
            ""
        };
        let action = if p.pending {
            r#"<span class="tag">공동 결재 중</span>"#.into()
        } else if data.can_propose && !cfg!(feature = "mobile") {
            format!(
                r#"<button id="budget-open" class="primary">{}</button>"#,
                if p.revision == 0 {
                    "예산 편성"
                } else {
                    "예산 변경 요청"
                }
            )
        } else {
            String::new()
        };
        let message = if self.submitted {
            r#"<p class="budget-notice" role="status">예산안을 제출했습니다. 결재 메뉴에서 진행 상황을 확인할 수 있습니다.</p>"#
        } else {
            ""
        };
        format!(
            r#"<section class="budget-page">
          <div class="row"><div><small>{term} · {scope}</small><h1>예산</h1></div>
          <div class="budget-actions"><button class="icon" id="budget-refresh" aria-label="예산 새로고침">{}</button>{management}{evidence}{action}</div></div>
          <div class="tabs"><button id="budget-term-1" aria-pressed="{}">1학기</button><button id="budget-term-2" aria-pressed="{}">2학기</button><span class="tag">{status}</span></div>
          {message}<dl class="glass budget-totals">{}</dl>
          <div class="row budget-label"><h2>부서별 집행 현황</h2><small>잔액 = 배정액 − 집행액 − 결의 중</small></div>
          {} </section>"#,
            icon("refresh"),
            p.semester == 1,
            p.semester == 2,
            p.balance.cards(),
            p.groups(self.selected)
        )
    }
    pub fn selected_label(&self) -> Option<String> {
        let line = self.period()?.lines.get(self.selected?)?;
        Some(format!(
            "{}학기 {} · {}",
            self.semester, line.department, line.name
        ))
    }
    pub fn panel(&self) -> String {
        let Some(line) = self.selected.and_then(|i| self.period()?.lines.get(i)) else {
            return empty("예산 항목을 선택하세요.");
        };
        let mut out = format!(
            r#"<small>{}학기 · {}</small><h3>{}</h3><dl class="budget-breakdown">{}</dl><hr>"#,
            self.semester,
            plain(&line.department),
            plain(&line.name),
            line.balance.cards()
        );
        match &self.entries {
            None if self.error => {
                out += r#"<p role="alert">내역을 불러오지 못했습니다.</p><button id="budget-retry">다시 시도</button>"#
            }
            None => out += "<p role=\"status\">집행 내역을 불러오는 중…</p>",
            Some(rows) if rows.is_empty() => out += &empty("집행 내역이 없습니다."),
            Some(rows) => {
                for e in rows {
                    let kind = match &e.seq {
                        Some(seq) => format!(
                            "전표 #{} · {}",
                            plain(seq),
                            if e.reversal { "취소" } else { "집행" }
                        ),
                        None => "사용 예정 · 결의 중".into(),
                    };
                    out += &format!(
                        r#"<article class="budget-entry"><small>{} · {kind}</small><p>{}</p><b>{}</b></article>"#,
                        plain(&e.date),
                        plain(&e.description),
                        won(e.amount)
                    );
                }
            }
        }
        out
    }
}

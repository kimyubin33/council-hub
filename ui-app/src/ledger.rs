//! One read-only snapshot drives the table, totals and both exports. The
//! balance on a row is the server's historical balance, never a filtered sum.
pub mod export;
mod render;
#[cfg(test)]
mod tests;
use crate::view::{empty, plain};
use core_types::{BudgetLineId, DepartmentId, JournalEntryId, Money, ReceiptId};
use serde::{Deserialize, Deserializer};

const PAGE: usize = 50;
fn decimal<'de, D: Deserializer<'de>>(d: D) -> Result<i128, D::Error> {
    String::deserialize(d)?
        .parse()
        .map_err(serde::de::Error::custom)
}
pub(crate) fn grouped(value: i128) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = if value < 0 {
        "-".to_string()
    } else {
        String::new()
    };
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c)
    }
    out
}
#[derive(Deserialize)]
pub struct Row {
    pub id: JournalEntryId,
    seq: String,
    pub date: String,
    description: String,
    department_id: Option<DepartmentId>,
    department: Option<String>,
    line_id: Option<BudgetLineId>,
    line: Option<String>,
    semester: Option<i16>,
    numbers: Vec<String>,
    title: Option<String>,
    version: Option<i32>,
    #[serde(deserialize_with = "decimal")]
    income: i128,
    #[serde(deserialize_with = "decimal")]
    expense: i128,
    #[serde(deserialize_with = "decimal")]
    balance: i128,
    original_id: Option<JournalEntryId>,
    original_seq: Option<String>,
    reverse_id: Option<JournalEntryId>,
    reverse_seq: Option<String>,
}
impl Row {
    #[cfg(target_arch = "wasm32")]
    pub fn ai_label(&self) -> String {
        format!("전표 {} · {}", self.seq, self.date)
    }
    fn related(&self) -> Option<(JournalEntryId, &str, &'static str)> {
        if let Some(id) = self.original_id {
            Some((id, self.original_seq.as_deref()?, "원전표"))
        } else {
            Some((self.reverse_id?, self.reverse_seq.as_deref()?, "정정 전표"))
        }
    }
    fn document(&self) -> String {
        self.title
            .as_ref()
            .map(|s| format!("{s} · v{}", self.version.unwrap_or(1)))
            .unwrap_or_default()
    }
    fn item(&self) -> String {
        self.line
            .as_ref()
            .map(|l| format!("{}학기 · {l}", self.semester.unwrap_or(1)))
            .unwrap_or_default()
    }
    fn flag(&self) -> &'static str {
        if self.reverse_id.is_some() {
            "정정됨"
        } else if self.original_id.is_some() {
            "정정"
        } else {
            ""
        }
    }
}
#[derive(Deserialize)]
pub struct Book {
    #[serde(default)]
    pub opened: bool,
    pub today: String,
    pub rows: Vec<Row>,
}
#[derive(Deserialize)]
pub struct Detail {
    pub id: JournalEntryId,
    pub can_reverse: bool,
    created_by: String,
    created_at: String,
    hash: String,
    prev_hash: String,
    lines: Vec<Line>,
    pub documents: Vec<Paper>,
    receipts: Vec<Receipt>,
}
#[derive(Deserialize)]
struct Line {
    code: String,
    name: String,
    #[serde(deserialize_with = "decimal")]
    debit: i128,
    #[serde(deserialize_with = "decimal")]
    credit: i128,
}
#[derive(Deserialize)]
pub struct Paper {
    pub title: String,
    number: i32,
    body: String,
    steps: Vec<Step>,
}
impl Paper {
    pub fn content(&self) -> String {
        format!(
            r#"<article class="doc-sheet lg-doc">{}</article>"#,
            crate::reviews::markdown(&self.body)
        )
    }
}
#[derive(Deserialize)]
struct Step {
    kind: String,
    name: String,
    delegated: bool,
    at: String,
}
#[derive(Deserialize)]
struct Receipt {
    number: String,
    id: Option<ReceiptId>,
    lost: bool,
    #[serde(deserialize_with = "decimal")]
    amount: i128,
}

#[derive(Default, Clone, PartialEq)]
pub struct Filter {
    pub start: String,
    pub end: String,
    pub department: String,
    pub line: String,
    pub min: String,
    pub max: String,
    pub query: String,
}
pub enum Proof {
    Valid { count: u64, seals: u64 },
    Mismatch { first: u64 },
}
impl Proof {
    pub fn parse(data: &serde_json::Value) -> Option<Self> {
        match data.get("ok")?.as_bool()? {
            true if data.get("first").is_none() => Some(Self::Valid {
                count: data.get("count")?.as_str()?.parse().ok()?,
                seals: data.get("seals")?.as_u64()?,
            }),
            false if data.get("count").is_none() => {
                let first = data.get("first")?.as_str()?.parse().ok()?;
                (first > 0).then_some(Self::Mismatch { first })
            }
            _ => None,
        }
    }
}
#[derive(Default)]
pub struct Desk {
    pub book: Option<Book>,
    pub filter: Filter,
    pub page: usize,
    pub selected: Option<JournalEntryId>,
    pub detail: Option<Detail>,
    pub proof: Option<Proof>,
    pub checking: bool,
    pub error: Option<&'static str>,
    pub notice: Option<&'static str>,
    #[cfg(target_arch = "wasm32")]
    pub sending: bool,
    #[cfg(target_arch = "wasm32")]
    pub retry: Option<serde_json::Value>,
}
impl Desk {
    pub fn filtered(&self) -> Result<Vec<&Row>, &'static str> {
        let book = self.book.as_ref().ok_or("장부를 불러오는 중입니다.")?;
        let f = &self.filter;
        let amount = |s: &str, default: i128| {
            if s.trim().is_empty() {
                Ok(default)
            } else {
                s.parse::<Money>()
                    .map(|n| i128::from(n.won()))
                    .map_err(|_| "금액은 0원 이상의 정수로 입력하세요.")
            }
        };
        let (min, max) = (amount(&f.min, 0)?, amount(&f.max, i128::MAX)?);
        if min > max {
            return Err("최소 금액이 최대 금액보다 큽니다.");
        }
        let valid = |d: &str| d.is_empty() || core_accounting::expense::planned_date(d).is_some();
        if !valid(&f.start) || !valid(&f.end) || (!f.end.is_empty() && f.start > f.end) {
            return Err("조회 기간의 시작일과 종료일을 확인하세요.");
        }
        let q = f.query.trim().to_lowercase();
        Ok(book
            .rows
            .iter()
            .filter(|r| {
                let size = r.income.abs().max(r.expense.abs());
                r.date >= f.start
                    && (f.end.is_empty() || r.date <= f.end)
                    && (f.department.is_empty()
                        || r.department_id
                            .is_some_and(|id| id.to_string() == f.department))
                    && (f.line.is_empty() || r.line_id.is_some_and(|id| id.to_string() == f.line))
                    && (min..=max).contains(&size)
                    && (q.is_empty()
                        || [
                            r.description.as_str(),
                            r.department.as_deref().unwrap_or_default(),
                            r.line.as_deref().unwrap_or_default(),
                            r.title.as_deref().unwrap_or_default(),
                            r.flag(),
                        ]
                        .into_iter()
                        .any(|s| s.to_lowercase().contains(&q))
                        || r.numbers.iter().any(|s| s.contains(&q))
                        || r.seq == q.trim_start_matches('#'))
            })
            .collect())
    }
    pub fn selected_row(&self) -> Option<&Row> {
        self.book
            .as_ref()?
            .rows
            .iter()
            .find(|r| Some(r.id) == self.selected)
    }
    pub fn select(&mut self, id: JournalEntryId) {
        self.detail = None;
        self.error = None;
        if let Some(index) = self
            .filtered()
            .ok()
            .and_then(|rows| rows.iter().position(|r| r.id == id))
        {
            self.page = index / PAGE;
        } else if let Some(index) = self
            .book
            .as_ref()
            .and_then(|b| b.rows.iter().position(|r| r.id == id))
        {
            self.filter = Filter::default();
            self.page = index / PAGE;
            self.notice = Some("연결된 전표가 조회 범위 밖이어서 필터를 초기화했습니다.");
        } else {
            self.selected = None;
            self.error = Some("해당 전표를 찾지 못했습니다. 장부를 새로고침하세요.");
            return;
        }
        self.selected = Some(id)
    }
}

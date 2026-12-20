//! Expense form shared by the live desktop view and rendering tests.
use crate::view::{empty, plain};
use core_accounting::expense::{ExpenseItem, Payment, expense_total, planned_date};
use core_types::{BudgetLineId, DepartmentId, DocumentId, DocumentVersionId, Money};
use serde::Deserialize;
use serde_json::{Value, json};

mod render;
#[cfg(test)]
mod tests;

#[derive(Deserialize)]
pub struct Book {
    pub joint_won: Option<i64>,
    pub department: Option<String>,
    pub department_id: Option<DepartmentId>,
    pub can_submit: bool,
    pub lines: Vec<Line>,
    pub requests: Vec<Request>,
}
#[derive(Deserialize)]
pub struct Line {
    pub id: BudgetLineId,
    pub name: String,
    pub semester: u8,
    pub remaining: String,
}
impl Line {
    pub fn balance(&self) -> Money {
        self.remaining.parse().unwrap_or(Money::ZERO)
    }
}

#[derive(Deserialize)]
pub struct Request {
    id: core_types::ExpenseId,
    pub document_id: DocumentId,
    version: DocumentVersionId,
    number: usize,
    pub title: String,
    department: String,
    line: String,
    amount: String,
    planned_on: String,
    payment: Payment,
    status: String,
    mine: bool,
    revision_data: Option<Rejected>,
}
#[derive(Deserialize)]
struct Rejected {
    purpose: String,
    disclosure: String,
    items: Vec<ExpenseItem>,
    budget_line_id: BudgetLineId,
    reason: String,
    quote_name: Option<String>,
}

#[derive(Default)]
pub struct Row {
    pub name: String,
    pub price: String,
    pub quantity: String,
    pub vendor: String,
}
impl Row {
    pub fn new() -> Self {
        Self {
            quantity: "1".into(),
            ..Self::default()
        }
    }
    pub fn item(&self) -> ExpenseItem {
        ExpenseItem {
            name: self.name.trim().into(),
            vendor: self.vendor.trim().into(),
            unit_price: self.price.trim().into(),
            quantity: self.quantity.parse().unwrap_or(0),
        }
    }
}

pub struct Attachment {
    pub name: String,
    pub data: String,
}
pub struct Form {
    pub step: usize,
    pub title: String,
    pub purpose: String,
    pub date: String,
    pub selected: Option<BudgetLineId>,
    pub rows: Vec<Row>,
    pub payment: Payment,
    pub disclosure: String,
    pub quote: Option<Attachment>,
    pub revision: Option<(DocumentId, DocumentVersionId)>,
    rejection: Option<String>,
}
impl Form {
    pub fn new() -> Self {
        Self {
            step: 0,
            title: String::new(),
            purpose: String::new(),
            date: String::new(),
            selected: None,
            rows: vec![Row::new()],
            payment: Payment::Card,
            disclosure: String::new(),
            quote: None,
            revision: None,
            rejection: None,
        }
    }
    pub fn revise(request: &Request) -> Option<Self> {
        let old = request.revision_data.as_ref()?;
        let mut reason = old.reason.clone();
        if let Some(name) = &old.quote_name {
            reason += &format!(" · 이전 첨부 파일 ‘{name}’은 필요하면 다시 첨부하세요.");
        }
        Some(Self {
            title: request.title.clone(),
            purpose: old.purpose.clone(),
            date: request.planned_on.clone(),
            selected: Some(old.budget_line_id),
            payment: request.payment,
            disclosure: old.disclosure.clone(),
            revision: Some((request.document_id, request.version)),
            rejection: Some(reason),
            rows: old
                .items
                .iter()
                .map(|i| Row {
                    name: i.name.clone(),
                    price: i.unit_price.clone(),
                    quantity: i.quantity.to_string(),
                    vendor: i.vendor.clone(),
                })
                .collect(),
            ..Self::new()
        })
    }
    pub fn line<'a>(&self, book: &'a Book) -> Option<&'a Line> {
        book.lines.iter().find(|l| Some(l.id) == self.selected)
    }
    pub fn total(&self) -> Result<Money, String> {
        let items: Vec<_> = self.rows.iter().map(Row::item).collect();
        expense_total(&items).map_err(|e| match e {
            core_accounting::Error::Overflow => "금액이 저장 범위를 넘습니다.".into(),
            _ => "품목과 거래처를 입력하고 단가와 수량은 1 이상의 정수로 입력하세요.".into(),
        })
    }
    pub fn check(&self, book: &Book, through: usize) -> Result<(), String> {
        if !book.can_submit || book.department_id.is_none() {
            return Err("결의서를 제출할 권한이 없습니다.".into());
        }
        if self.title.trim().is_empty()
            || self.purpose.trim().is_empty()
            || planned_date(&self.date).is_none()
        {
            return Err("제목과 사용 목적, 올바른 사용 예정일을 입력하세요.".into());
        }
        if through == 0 {
            return Ok(());
        }
        let Some(line) = self.line(book).filter(|l| l.balance() > Money::ZERO) else {
            return Err("잔액이 있는 예산 항목을 선택하세요.".into());
        };
        if through == 1 {
            return Ok(());
        }
        let amount = self.total()?;
        if let Ok(over) = amount.checked_sub(line.balance())
            && over > Money::ZERO
        {
            return Err(format!(
                "예산 잔액을 {over} 초과합니다. 금액을 줄이거나 예산 변경 승인을 먼저 받으세요."
            ));
        }
        if through >= 3 && self.disclosure.trim().is_empty() {
            return Err("이해관계를 신고하세요. 없으면 ‘해당 없음’을 입력하세요.".into());
        }
        Ok(())
    }
    pub fn subject(&self, book: &Book) -> Option<core_types::workspace::ReviewSubject> {
        if self.step != 3 || self.check(book, 3).is_err() {
            return None;
        }
        Some(core_types::workspace::ReviewSubject::Expense {
            title: self.title.trim().into(),
            purpose: self.purpose.trim().into(),
            planned_on: self.date.clone(),
            budget_line_id: self.selected?,
            item_names: self.rows.iter().map(|r| r.name.trim().to_owned()).collect(),
            has_quote: self.quote.is_some(),
        })
    }
    pub fn payload(&self, book: &Book) -> Result<Value, String> {
        self.check(book, 3)?;
        let items: Vec<_> = self.rows.iter().map(Row::item).collect();
        Ok(
            json!({"department_id":book.department_id,"title":self.title.trim(),"purpose":self.purpose.trim(),
                "planned_on":self.date,"budget_line_id":self.selected,"items":items,
                "total":self.total()?.won().to_string(),"payment":self.payment,"disclosure":self.disclosure.trim(),
                "quote":self.quote.as_ref().map(|q|json!({"name":q.name,"data":q.data})),
                "revises":self.revision.map(|(id,version)|json!({"document_id":id,"target":{"version":version,"round":1}}))
            }),
        )
    }
}

pub mod import;
mod render;
#[cfg(test)]
mod tests;

use core_accounting::bank::{Columns, Link, Movement, Posting, Statement};
use core_types::{JournalEntryId, StatementId};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Overview {
    pub months: Vec<Month>,
    pub presets: Vec<Preset>,
    pub edit: bool,
    cashier: bool,
    pub today: String,
    alternate: Option<String>,
}
#[derive(Deserialize)]
pub struct Month {
    pub id: StatementId,
    pub month: String,
    operator: String,
    #[serde(default)]
    mine: bool,
    bank_balance: String,
    book_balance: String,
    difference: String,
    paired: usize,
    total: usize,
    noted: usize,
    pending: usize,
    unpaired: usize,
    pub revision: i32,
    pub closed: bool,
    updated: String,
}
#[derive(Deserialize)]
pub struct Preset {
    pub bank: String,
    pub columns: Columns,
}
#[derive(Deserialize)]
pub struct Detail {
    pub id: StatementId,
    pub revision: i32,
    bank: String,
    pub rows: Vec<Movement>,
    pub postings: Vec<Posting>,
    pub links: Vec<Option<Link>>,
    pub edit: bool,
}
pub struct Preview {
    pub grid: import::Grid,
    pub bank: String,
    pub columns: Columns,
    pub ready: Option<Statement>,
}
#[derive(Default)]
pub struct Desk {
    pub overview: Option<Overview>,
    pub detail: Option<Detail>,
    pub file: Option<Preview>,
    pub row: Option<usize>,
    pub entry: Option<JournalEntryId>,
    pub error: Option<String>,
    pub notice: Option<&'static str>,
    pub busy: bool,
    #[cfg(target_arch = "wasm32")]
    pub retry: Option<serde_json::Value>,
}
impl Desk {
    pub fn previous(&self, s: &Statement) -> Option<&Month> {
        let date = s.rows.first()?.date.get(..7)?;
        self.overview
            .as_ref()?
            .months
            .iter()
            .find(|m| m.month == date)
    }
}

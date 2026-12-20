//! The WebView sends only the five mapped fields, never a workbook. Monetary
//! values cross JS boundaries as canonical signed decimal strings.
use crate::expense::planned_date;
use core_types::JournalEntryId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::Date;

pub const MAX_ROWS: usize = 2000;
pub const MAX_COLS: usize = 100;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Columns {
    /// Date, deposit, withdrawal, running balance, memo. Zero-based.
    pub fields: [usize; 5],
    pub skip: usize,
}
impl Columns {
    pub fn valid(&self) -> bool {
        self.skip <= 100
            && self.fields.iter().all(|&i| i < MAX_COLS)
            && BTreeSet::from(self.fields).len() == 5
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub date: String,
    pub delta: String,
    pub balance: String,
    pub memo: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub bank: String,
    pub columns: Columns,
    pub rows: Vec<Movement>,
}
pub(crate) fn won(s: &str) -> Option<i64> {
    let n = s.parse::<i64>().ok()?;
    (n.to_string() == s && n != i64::MIN).then_some(n)
}
pub fn valid_text(s: &str, limit: usize) -> bool {
    !s.trim().is_empty()
        && s == s.trim()
        && s.chars().count() <= limit
        && !s.chars().any(char::is_control)
}
impl Statement {
    /// Reject a gap, unsorted transactions or a file spanning two months.
    pub fn month(&self) -> Option<Date> {
        if !valid_text(&self.bank, 40) || !self.columns.valid() || self.rows.len() > MAX_ROWS {
            return None;
        }
        let first = planned_date(&self.rows.first()?.date)?;
        let mut last = first;
        let mut prior: Option<i64> = None;
        for row in &self.rows {
            let date = planned_date(&row.date)?;
            let delta = won(&row.delta)?;
            let balance = won(&row.balance)?;
            if delta == 0
                || date < last
                || date.year() != first.year()
                || date.month() != first.month()
                || (!row.memo.is_empty() && !valid_text(&row.memo, 200))
                || prior.is_some_and(|p| p.checked_add(delta) != Some(balance))
            {
                return None;
            }
            last = date;
            prior = Some(balance);
        }
        first.replace_day(1).ok()
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Posting {
    pub id: JournalEntryId,
    pub seq: String,
    pub date: String,
    pub delta: String,
    pub description: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Link {
    Auto { entry: JournalEntryId },
    Manual { entry: JournalEntryId },
    Missing { reason: String },
}
impl Link {
    pub fn entry(&self) -> Option<JournalEntryId> {
        match self {
            Self::Auto { entry } | Self::Manual { entry } => Some(*entry),
            Self::Missing { .. } => None,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Auto,
    Pair { row: usize, entry: JournalEntryId },
    Missing { row: usize, reason: String },
    Undo { row: usize },
}

/// Choose the closest date, then the earliest posting in server order. An
/// entry can be used once. An explicit unlink stays unlinked until Auto.
pub fn apply(
    rows: &[Movement],
    books: &[Posting],
    links: &mut [Option<Link>],
    action: Action,
) -> Option<()> {
    if rows.len() != links.len() {
        return None;
    }
    let mut free: BTreeMap<_, _> = books.iter().map(|p| (p.id, p)).collect();
    for (r, link) in rows.iter().zip(links.iter()) {
        if let Some(id) = link.as_ref().and_then(Link::entry)
            && free.remove(&id)?.delta != r.delta
        {
            return None;
        }
    }
    match action {
        Action::Undo { row } => {
            links.get_mut(row)?.take()?;
        }
        Action::Missing { row, reason } => {
            if links.get(row)?.is_some() || !valid_text(&reason, 300) {
                return None;
            }
            links[row] = Some(Link::Missing { reason });
        }
        Action::Pair { row, entry } => {
            if links.get(row)?.is_some() || rows[row].delta != free.get(&entry)?.delta {
                return None;
            }
            links[row] = Some(Link::Manual { entry });
        }
        Action::Auto => {
            let mut by_day: BTreeMap<_, std::collections::VecDeque<_>> = BTreeMap::new();
            for p in books.iter().filter(|p| free.contains_key(&p.id)) {
                let day = planned_date(&p.date)?.to_julian_day();
                by_day
                    .entry((p.delta.as_str(), day))
                    .or_default()
                    .push_back(p.id);
            }
            let days = rows
                .iter()
                .map(|r| planned_date(&r.date).map(|d| d.to_julian_day()))
                .collect::<Option<Vec<_>>>()?;
            // Prioritize all exact matches before consuming nearby days.
            for offset in [0, -1, 1, -2, 2, -3, 3] {
                for ((r, day), slot) in rows.iter().zip(&days).zip(links.iter_mut()) {
                    if slot.is_none()
                        && let Some(entry) = by_day
                            .get_mut(&(r.delta.as_str(), day + offset))
                            .and_then(|q| q.pop_front())
                    {
                        *slot = Some(Link::Auto { entry });
                    }
                }
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn movement(day: u8, delta: i64, balance: i64) -> Movement {
        Movement {
            date: format!("2026-06-{day:02}"),
            delta: delta.to_string(),
            balance: balance.to_string(),
            memo: String::new(),
        }
    }
    fn posting(day: u8, delta: i64) -> Posting {
        Posting {
            id: JournalEntryId::generate(),
            seq: "1".into(),
            date: format!("2026-06-{day:02}"),
            delta: delta.to_string(),
            description: String::new(),
        }
    }
    #[test]
    fn only_contiguous_in_order_single_month_statements() {
        let mut s = Statement {
            bank: "가상 은행".into(),
            columns: Columns {
                fields: [0, 1, 2, 3, 4],
                skip: 1,
            },
            rows: vec![movement(1, 100, 500), movement(1, -20, 480)],
        };
        assert!(s.month().is_some());
        for bad in [
            movement(2, -20, 481),
            movement(32, -20, 480),
            movement(2, 0, 500),
            Movement {
                date: "2026-07-01".into(),
                ..movement(1, -20, 480)
            },
        ] {
            s.rows[1] = bad;
            assert!(s.month().is_none());
        }
        s.rows.pop();
        s.columns.fields[4] = 1;
        assert!(s.month().is_none());
    }
    #[test]
    fn prioritize_exact_then_three_days_and_never_reuse() {
        let r = [
            movement(2, 100, 100),
            movement(5, 100, 200),
            movement(6, 100, 300),
            movement(7, 100, 400),
        ];
        let b = [
            posting(5, 100),
            posting(9, 100),
            posting(3, -100),
            posting(11, 100),
        ];
        let mut l = [None, None, None, None];
        assert_eq!(apply(&r, &b, &mut l, Action::Auto), Some(()));
        assert_eq!(
            l,
            [
                None,
                Some(Link::Auto { entry: b[0].id }),
                None,
                Some(Link::Auto { entry: b[1].id })
            ]
        );
        let mut single = [None];
        assert_eq!(apply(&r[..1], &b, &mut single, Action::Auto), Some(()));
        assert_eq!(single[0], l[1]);
    }
    #[test]
    fn manual_preserves_sign_amount_and_missing_reason() {
        let r = [movement(1, 100, 100), movement(2, 100, 200)];
        let b = [posting(5, 100), posting(1, -100), posting(2, 200)];
        let mut l = [None, None];
        assert_eq!(apply(&r, &b, &mut l, Action::Auto), Some(()));
        assert_eq!(l[0], None);
        for p in &b {
            assert_eq!(
                apply(
                    &r,
                    &b,
                    &mut l,
                    Action::Pair {
                        row: 0,
                        entry: p.id
                    }
                ),
                None
            );
        }
        assert!(apply(&r, &b, &mut l, Action::Undo { row: 1 }).is_some());
        assert!(
            apply(
                &r,
                &b,
                &mut l,
                Action::Pair {
                    row: 0,
                    entry: b[0].id
                }
            )
            .is_some()
        );
        assert!(
            apply(
                &r,
                &b,
                &mut l,
                Action::Missing {
                    row: 1,
                    reason: " ".into()
                }
            )
            .is_none()
        );
        assert!(
            apply(
                &r,
                &b,
                &mut l,
                Action::Missing {
                    row: 1,
                    reason: "미기장".into()
                }
            )
            .is_some()
        );
        assert!(apply(&r, &b, &mut l, Action::Auto).is_some());
        assert!(matches!(l[1], Some(Link::Missing { .. })));
    }
}

//! Amounts sent through the desktop bridge stay decimal strings. Accept JSON
//! integers as well, but never round a floating-point price or quantity.
use crate::Error;
use core_types::Money;
use serde::{Deserialize, Deserializer, Serialize};
use time::{Date, Month};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExpenseItem {
    pub name: String,
    #[serde(deserialize_with = "decimal")]
    pub unit_price: String,
    pub quantity: u32,
    pub vendor: String,
}

pub fn decimal<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Price {
        Text(String),
        Integer(i64),
    }
    Ok(match Price::deserialize(d)? {
        Price::Text(s) => s,
        Price::Integer(n) => n.to_string(),
    })
}

impl ExpenseItem {
    pub fn amount(&self) -> Result<Money, Error> {
        let price = self
            .unit_price
            .parse::<Money>()
            .map_err(|_| Error::InvalidDetails)?;
        if price == Money::ZERO || self.quantity == 0 {
            return Err(Error::InvalidDetails);
        }
        price
            .checked_mul(self.quantity)
            .map_err(|_| Error::Overflow)
    }
}

pub fn expense_total(items: &[ExpenseItem]) -> Result<Money, Error> {
    if !(1..=50).contains(&items.len()) {
        return Err(Error::InvalidDetails);
    }
    items.iter().try_fold(Money::ZERO, |sum, item| {
        for text in [&item.name, &item.vendor] {
            if text.trim().is_empty()
                || text.chars().count() > 80
                || text.chars().any(char::is_control)
            {
                return Err(Error::InvalidDetails);
            }
        }
        sum.checked_add(item.amount()?).map_err(|_| Error::Overflow)
    })
}

pub fn planned_date(s: &str) -> Option<Date> {
    if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
        return None;
    }
    let year: i32 = s[..4].parse().ok()?;
    let month = Month::try_from(s[5..7].parse::<u8>().ok()?).ok()?;
    let day = s[8..].parse().ok()?;
    if year <= 0 || s.contains('+') {
        return None;
    }
    Date::from_calendar_date(year, month, day).ok()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Payment {
    Card,
    Transfer,
    Personal,
    Advance,
}
impl Payment {
    pub const ALL: [Self; 4] = [Self::Card, Self::Transfer, Self::Personal, Self::Advance];
    pub fn label(self) -> &'static str {
        match self {
            Self::Card => "카드",
            Self::Transfer => "이체",
            Self::Personal => "개인 대납",
            Self::Advance => "선지급",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn totals_never_round_or_wrap() {
        let mut row = ExpenseItem {
            name: "생수".into(),
            vendor: "매점".into(),
            quantity: 3,
            unit_price: "1,200".into(),
        };
        assert_eq!(
            expense_total(&[row.clone(), row.clone()]).map(Money::won),
            Ok(7200)
        );
        row.unit_price = i64::MAX.to_string();
        assert_eq!(row.amount(), Err(Error::Overflow));
        row.quantity = 1;
        assert_eq!(
            expense_total(&[row.clone(), row.clone()]),
            Err(Error::Overflow)
        );
        for price in ["-50", "1.5", "0", "9,99"] {
            row.unit_price = price.into();
            assert!(row.amount().is_err());
        }
    }
    #[test]
    fn checks_calendar_fields_and_vendors() {
        assert!(planned_date("2028-02-29").is_some());
        for day in [
            "2026-02-29",
            "2026-02-1",
            "2026-13-02",
            "2026-04-31",
            "0000-01-01",
        ] {
            assert!(planned_date(day).is_none());
        }
        let row = ExpenseItem {
            name: "용지".into(),
            vendor: " ".into(),
            quantity: 1,
            unit_price: "6000".into(),
        };
        assert_eq!(expense_total(&[row]), Err(Error::InvalidDetails));
    }
}

//! One organization, one start. The opening amount precedes the first
//! imported movement. Only the movements contribute to period totals.
use crate::{
    bank::{MAX_ROWS, Movement, valid_text, won},
    expense::planned_date,
};
use serde::{Deserialize, Serialize};
use time::Date;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub date: String,
    pub initial: String,
    pub verified: String,
    pub rows: Vec<Movement>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Totals {
    pub income: i128,
    pub expense: i128,
    pub balance: i64,
}

impl Opening {
    pub fn check(&self, today: Date) -> Result<Totals, String> {
        let mut prior = planned_date(&self.date)
            .filter(|d| *d <= today)
            .ok_or("장부 시작일은 오늘까지의 날짜로 입력하세요.")?;
        let mut balance = won(&self.initial)
            .filter(|n| *n >= 0)
            .ok_or("기초 잔액을 원 단위로 입력하세요.")?;
        let verified = won(&self.verified)
            .filter(|n| *n >= 0)
            .ok_or("확인한 통장 잔액을 원 단위로 입력하세요.")?;
        if self.rows.len() > MAX_ROWS {
            return Err(format!("최대 {MAX_ROWS}건까지 가져올 수 있습니다."));
        }
        let (mut income, mut expense) = (0i128, 0i128);
        for (i, r) in self.rows.iter().enumerate() {
            let err = |msg: &str| format!("{}번째 거래의 {msg}", i + 1);
            prior = planned_date(&r.date)
                .filter(|d| *d >= prior && *d <= today)
                .ok_or_else(|| err("날짜와 정렬 순서를 확인하세요."))?;
            if !valid_text(&r.memo, 200) {
                return Err(err("적요를 1~200자로 입력하세요."));
            }
            let delta = won(&r.delta)
                .filter(|d| *d != 0)
                .ok_or_else(|| err("금액을 확인하세요."))?;
            if delta > 0 {
                income += i128::from(delta)
            } else {
                expense -= i128::from(delta)
            }
            balance = balance
                .checked_add(delta)
                .ok_or_else(|| err("금액이 너무 큽니다."))?;
            if won(&r.balance) != Some(balance) {
                return Err(err(&format!(
                    "잔액이 맞지 않습니다. 계산한 잔액은 {balance}원입니다."
                )));
            }
        }
        if balance != verified {
            return Err(format!(
                "계산한 잔액 {balance}원과 확인한 통장 잔액이 다릅니다. 기초 잔액과 거래 내역을 확인하세요."
            ));
        }
        Ok(Totals {
            income,
            expense,
            balance,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_precedes_movements_and_handles_months_and_large_amounts() -> Result<(), String> {
        let day =
            Date::from_calendar_date(2026, time::Month::March, 5).map_err(|e| e.to_string())?;
        let mut p = Opening {
            date: "2026-02-28".into(),
            initial: "9007199254740993".into(),
            verified: "9007199254740993".into(),
            rows: vec![],
        };
        assert_eq!(p.check(day)?.income, 0);
        p.rows.push(Movement {
            date: p.date.clone(),
            delta: "20".into(),
            balance: "9007199254741013".into(),
            memo: "회비".into(),
        });
        assert!(p.check(day).is_err());
        p.rows.push(Movement {
            date: "2026-03-05".into(),
            delta: "-20".into(),
            balance: p.verified.clone(),
            memo: "환불".into(),
        });
        assert_eq!(
            p.check(day)?,
            Totals {
                income: 20,
                expense: 20,
                balance: 9007199254740993
            }
        );
        for date in ["2026-02-27", "2026-02-29", "2026-03-06"] {
            p.rows[1].date = date.into();
            assert!(p.check(day).is_err());
        }
        Ok(())
    }
    #[test]
    fn rejects_forged_totals_overflow_and_empty_memos() {
        let mut p = Opening {
            date: "2026-02-28".into(),
            initial: "10".into(),
            verified: "20".into(),
            rows: vec![Movement {
                date: "2026-02-28".into(),
                delta: "10".into(),
                balance: "30".into(),
                memo: "간식".into(),
            }],
        };
        assert!(p.check(Date::MAX).is_err());
        p.rows[0].balance = "20".into();
        p.rows[0].memo.clear();
        assert!(p.check(Date::MAX).is_err());
        p.rows[0].memo = "수입".into();
        p.initial = i64::MAX.to_string();
        assert!(p.check(Date::MAX).is_err());
    }
}

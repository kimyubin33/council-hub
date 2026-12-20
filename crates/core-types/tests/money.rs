#![allow(clippy::unwrap_used)]

use core_types::{Money, MoneyError};

#[test]
fn whole_won_round_trips_through_text_and_json_including_large_amounts() {
    for (raw, formatted) in [
        (0, "0원"),
        (1, "1원"),
        (999, "999원"),
        (1000, "1,000원"),
        (1_250_000, "1,250,000원"),
        (9_007_199_254_740_993, "9,007,199,254,740,993원"),
        (i64::MAX, "9,223,372,036,854,775,807원"),
    ] {
        let amount = Money::new(raw).unwrap();
        assert_eq!(amount.won(), raw);
        assert_eq!(amount.to_string(), formatted);
        assert_eq!(formatted.parse(), Ok(amount));
        let json = serde_json::to_string(&amount).unwrap();
        assert_eq!(json, raw.to_string());
        assert_eq!(serde_json::from_str::<Money>(&json).unwrap(), amount);
    }
}

#[test]
fn never_turn_an_invalid_amount_into_a_different_payment() {
    assert_eq!(Money::new(-1), Err(MoneyError::Negative));
    assert_eq!(Money::new(i64::MIN), Err(MoneyError::Negative));
    for input in [
        "",
        "원",
        "  ",
        "-1",
        "−1",
        "1.50",
        "1e3",
        "1 000",
        "10,00",
        "1234,000",
        ",123",
        "1,,000",
        "1,000,",
        "10원원",
        "100달러",
        "+50",
        "수량 1,000",
        "９９",
    ] {
        assert!(input.parse::<Money>().is_err(), "{input}");
    }
    for json in [
        "-1",
        "1.0",
        "1e3",
        "9223372036854775808",
        r#""100""#,
        "null",
    ] {
        assert!(serde_json::from_str::<Money>(json).is_err(), "{json}");
    }
    assert_eq!(
        "9223372036854775808".parse::<Money>(),
        Err(MoneyError::Overflow)
    );
    assert_eq!("  350,000 원  ".parse(), Money::new(350_000));
}

#[test]
fn cost_and_remaining_balance_are_checked_at_the_boundary() {
    let one = Money::new(1).unwrap();
    let max = Money::new(i64::MAX).unwrap();
    assert_eq!(max.checked_add(one), Err(MoneyError::Overflow));
    assert_eq!(Money::ZERO.checked_sub(one), Err(MoneyError::Negative));
    assert_eq!(max.checked_sub(max), Ok(Money::ZERO));
    assert_eq!(max.checked_mul(2), Err(MoneyError::Overflow));
    assert_eq!(max.checked_mul(0), Ok(Money::ZERO));
    let posters = Money::new(2_000).unwrap().checked_mul(60).unwrap();
    let signs = Money::new(30_000).unwrap().checked_mul(2).unwrap();
    let total = posters.checked_add(signs).unwrap();
    assert_eq!(total.won(), 180_000);
    assert_eq!(
        Money::new(700_000).unwrap().checked_sub(total),
        Money::new(520_000)
    );
    assert_eq!(
        Money::new(179_999).unwrap().checked_sub(total),
        Err(MoneyError::Negative)
    );
}

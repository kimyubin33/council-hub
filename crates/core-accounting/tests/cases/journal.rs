use super::*;

pub(super) fn pair(a: AccountId, b: AccountId, n: i64) -> Vec<Line> {
    vec![Line::debit(a, won(n)), Line::credit(b, won(n))]
}

#[test]
fn every_line_has_one_positive_side_and_every_entry_balances() {
    let a = AccountId::generate();
    let b = AccountId::generate();
    let split = vec![
        Line::debit(a, won(100)),
        Line::credit(b, won(30)),
        Line::credit(b, won(70)),
    ];
    let entry = Entry::checked(day(1), split.clone(), &[]).unwrap();
    assert_eq!(entry.lines(), split);
    for malformed in [
        vec![],
        vec![Line::debit(a, won(1))],
        pair(a, b, 0),
        vec![
            Line {
                account: a,
                debit: won(1),
                credit: won(1)
            };
            2
        ],
        vec![Line::debit(a, won(100)), Line::credit(b, won(99))],
    ] {
        assert_eq!(
            Entry::checked(day(1), malformed, &[]),
            Err(Error::InvalidEntry)
        );
    }
    let mut overflow = pair(a, b, i64::MAX);
    overflow.extend(pair(a, b, 1));
    assert_eq!(Entry::checked(day(1), overflow, &[]), Err(Error::Overflow));
    assert!(won(i64::MAX).checked_mul(2).is_err());
}

#[test]
fn bank_balance_uses_seoul_date_not_append_order_and_keeps_the_sign() {
    let bank = AccountId::generate();
    let fees = AccountId::generate();
    let entries = [
        Entry::checked(day(3), pair(bank, fees, i64::MAX), &[]).unwrap(),
        Entry::checked(day(1), pair(fees, bank, 1), &[]).unwrap(),
        Entry::checked(day(3), pair(bank, fees, 2), &[]).unwrap(),
    ];
    assert_eq!(balance_at(&entries, bank, day(2)), -1);
    assert_eq!(balance_at(&entries, bank, day(3)), i128::from(i64::MAX) + 1);
    assert_eq!(
        balance_at(&entries, fees, day(3)),
        -i128::from(i64::MAX) - 1
    );
}

#[test]
fn even_a_correction_must_use_an_open_month() {
    let bank = AccountId::generate();
    let fees = AccountId::generate();
    let closed = [(2026, Month::December)];
    for d in [day(1), day(31)] {
        for lines in [pair(bank, fees, 15), pair(fees, bank, 15)] {
            assert_eq!(Entry::checked(d, lines, &closed), Err(Error::ClosedPeriod));
        }
    }
    for (year, month) in [(2027, Month::January), (2025, Month::December)] {
        let d = Date::from_calendar_date(year, month, 1).unwrap();
        Entry::checked(d, pair(fees, bank, 15), &closed).unwrap();
    }
}

#[test]
fn two_tentative_requests_do_not_spend_the_same_budget_twice() {
    let mut budget = BudgetLine::new(won(300_000));
    let first = ExpenseId::generate();
    let second = ExpenseId::generate();
    for _ in 0..2 {
        budget.check_available(won(180_000)).unwrap();
    }
    budget.reserve(first, won(180_000)).unwrap();
    assert_eq!(budget.reserve(first, won(1)), Err(Error::Duplicate));
    assert_eq!(budget.reserve(second, won(180_000)), Err(Error::OverBudget));
    assert_eq!(budget.available(), won(120_000));
    assert_eq!(
        budget.settle(first, won(160_000), "  "),
        Err(Error::ReasonRequired)
    );
    assert_eq!(
        budget.settle(first, won(190_000), "단가 변경"),
        Err(Error::ExtraApprovalRequired)
    );
    assert_eq!(budget.available(), won(120_000));
    budget.settle(first, won(160_000), "수량 감소").unwrap();
    assert_eq!(budget.spent(), won(160_000));
    assert_eq!(budget.available(), won(140_000));
    assert_eq!(
        budget.settle(first, won(160_000), "수량 감소"),
        Err(Error::NotReserved)
    );
    assert_eq!(budget.reserve(first, won(1)), Err(Error::Duplicate));
    budget.reserve(second, won(140_000)).unwrap();
    assert_eq!(budget.available(), Money::ZERO);
    budget.settle(second, won(140_000), "").unwrap();
    assert_eq!(budget.spent(), won(300_000));
}

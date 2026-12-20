use super::journal::pair;
use super::*;
use proptest::prelude::*;

// Each run exercises at least 96 * 64 transactions. Use independent signed
// totals instead of recomputing the oracle from the journal's own lines.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn generated_book_balances_at_every_cutoff(
        rows in prop::collection::vec(
            (1u8..=31, 1i64..=1_000_000, any::<bool>(), 0usize..3), 64..=100
        )
    ) {
        let bank = AccountId::generate();
        let accounts = [AccountId::generate(), AccountId::generate(), AccountId::generate()];
        let mut entries = Vec::new();
        let mut daily = [[0_i128; 4]; 32];
        for (date, n, income, index) in rows {
            let (a, b) = if income { (bank, accounts[index]) } else { (accounts[index], bank) };
            let lines = pair(a, b, n);
            let mut bad = lines.clone();
            bad[0].debit = won(n + 1);
            prop_assert_eq!(Entry::checked(day(date), bad, &[]), Err(Error::InvalidEntry));
            let closed = [(2026, Month::December)];
            prop_assert_eq!(Entry::checked(day(date), lines.clone(), &closed), Err(Error::ClosedPeriod));
            let entry = Entry::checked(day(date), lines, &[]).unwrap();
            let net: i128 = entry.lines().iter()
                .map(|line| i128::from(line.debit.won()) - i128::from(line.credit.won()))
                .sum();
            prop_assert_eq!(net, 0);
            entries.push(entry);
            let change = i128::from(if income {n} else {-n});
            daily[date as usize][0] += change;
            daily[date as usize][index + 1] -= change;
        }
        for (index, account) in [bank, accounts[0], accounts[1], accounts[2]].into_iter().enumerate() {
            let mut expected = 0;
            for date in 1..=31 {
                expected += daily[date as usize][index];
                prop_assert_eq!(balance_at(&entries, account, day(date)), expected);
            }
        }
    }

    #[test]
    fn independent_budget_lines_never_go_negative(
        rows in prop::collection::vec(
            (0usize..3, 1i64..=40_000, any::<bool>(), any::<bool>()), 64..=100
        )
    ) {
        let mut budgets = [300_000, 180_000, 120_000].map(|n| BudgetLine::new(won(n)));
        let mut remaining = [300_000_i64, 180_000, 120_000];
        let mut spent = [0i64; 3];
        for (index, n, settle, discount) in rows {
            let id = ExpenseId::generate();
            let result = budgets[index].reserve(id, won(n));
            if n > remaining[index] {
                prop_assert_eq!(result, Err(Error::OverBudget));
            } else {
                prop_assert_eq!(result, Ok(()));
                remaining[index] -= n;
                if settle {
                    let actual = if discount { (n / 2).max(1) } else { n };
                    budgets[index].settle(id, won(actual), "할인 적용").unwrap();
                    remaining[index] += n - actual;
                    spent[index] += actual;
                }
            }
            for i in 0..3 {
                prop_assert_eq!(budgets[i].available().won(), remaining[i]);
                prop_assert_eq!(budgets[i].spent().won(), spent[i]);
                prop_assert!(remaining[i] >= 0);
            }
        }
    }

    #[test]
    fn posting_requires_every_gate(
        signatures in 0u8..4, paper in any::<bool>(), acting in any::<bool>(), has_file in any::<bool>()
    ) {
        let mut c = Council::new();
        let (mut doc, binding) = c.submit(c.lead, "지출 결의");
        if signatures & 1 != 0 {
            c.approve(&mut doc, binding, c.chair);
        }
        if signatures & 2 != 0 {
            c.approve(&mut doc, binding, c.vice);
        }
        let mut receipts = vec![];
        if has_file {
            receipts.push(if paper { c.confirmed() } else { c.pending() });
        }
        if acting {
            c.book.schedule(DelegationId::generate(), &c.chair, &c.cashier, 1, 50).unwrap();
            c.book.advance_to(1).unwrap();
        }
        let permitted = signatures == 3 && has_file && paper && !acting;
        prop_assert_eq!(c.post(&doc, binding, c.cashier, &receipts).is_ok(), permitted);
    }
}

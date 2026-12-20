use super::ledger::{Books, posting};
use super::*;
use sha2::{Digest, Sha256};

#[test]
fn canonical_json_is_compact_sorted_and_independent_of_row_fetch_order() {
    let c = Council::new();
    let mut b = Books::new(&c);
    b.income(&c, day(1), 1);
    let mut p = posting(&c, day(2), 2);
    p.description = "회비 \"입금\"\n1차";
    p.line_ids.sort();
    p.line_ids.reverse();
    let [credit, debit] = [p.line_ids[1], p.line_ids[0]];
    let mut record = b
        .ledger
        .post(
            p,
            Transaction::Income {
                deposit: b.bank,
                source: b.fees,
                amount: won(123),
            },
        )
        .unwrap()
        .clone();
    let expected = format!(
        concat!(
            r#"{{"created_at":0,"created_by":"{}","description":"회비 \"입금\"\n1차","#,
            r#""entry_date":"2026-12-02","expense_id":null,"id":"{}","lines":["#,
            r#"{{"account_id":"{}","budget_line_id":null,"credit":123,"debit":0,"entry_id":"{}","id":"{}"}},"#,
            r#"{{"account_id":"{}","budget_line_id":null,"credit":0,"debit":123,"entry_id":"{}","id":"{}"}}],"#,
            r#""org_id":"{}","reverses_entry_id":null,"seq":2}}"#
        ),
        c.cashier.user_id,
        record.id,
        b.fees,
        record.id,
        credit,
        b.bank,
        record.id,
        debit,
        c.lead.org_id
    );
    let first = &b.ledger.records()[0];
    assert_eq!(first.prev_hash, [0; 32]);
    assert_eq!(record.prev_hash, first.hash);
    let expected_hash: [u8; 32] = Sha256::new()
        .chain_update(first.hash)
        .chain_update(expected.as_bytes())
        .finalize()
        .into();
    assert_eq!(record.canonical_json().unwrap(), expected.as_bytes());
    assert_eq!(record.hash, expected_hash);
    record.lines.reverse();
    assert_eq!(record.calculated_hash().unwrap(), expected_hash);
    let rows = [first.clone(), record];
    assert_eq!(
        verify_chain(c.lead.org_id, &rows, None),
        b.ledger.verify(None)
    );
}

#[test]
fn reports_the_first_inconsistent_sequence_and_checks_a_previously_saved_seal() {
    let c = Council::new();
    let mut b = Books::new(&c);
    let org = c.lead.org_id;
    assert_eq!(b.ledger.verify(None).unwrap().seq, 0);
    for i in 1..=3 {
        b.income(&c, day(i), i64::from(i) * 500);
    }
    let seal = b.ledger.verify(None).unwrap();
    b.income(&c, day(4), 550);
    let rows = b.ledger.records();
    assert_eq!(b.ledger.verify(Some(seal)).unwrap().seq, 4);
    assert_eq!(
        verify_chain(org, &rows[..2], Some(seal)).unwrap_err().seq,
        3
    );
    assert_eq!(
        verify_chain(OrgId::generate(), rows, None).unwrap_err().seq,
        1
    );
    for field in 0..13 {
        let mut copy = rows.to_vec();
        let r = &mut copy[1];
        match field {
            0 => r.description.push('!'),
            1 => r.created_by = c.second.user_id,
            2 => r.created_at_micros += 1,
            3 => r.entry_date = day(5),
            4 => r.prev_hash[2] ^= 1,
            5 => r.hash[3] ^= 1,
            6 => r.lines[0].account_id = AccountId::generate(),
            7 => r.lines[0].budget_line_id = Some(BudgetLineId::generate()),
            8 => r.lines[0].credit = won(7),
            9 => r.expense_id = Some(ExpenseId::generate()),
            10 => r.reverses_entry_id = Some(rows[0].id),
            11 => {
                copy.remove(1);
            }
            _ => copy.swap(1, 2),
        }
        assert_eq!(
            verify_chain(org, &copy, None).unwrap_err().seq,
            2,
            "field {field}"
        );
    }
    let mut different = Books::new(&c);
    for _ in 0..4 {
        different.income(&c, day(1), 100);
    }
    assert_eq!(different.ledger.verify(Some(seal)).unwrap_err().seq, 3);
}

#[test]
fn synthetic_statement_matches_bank_and_income_to_the_won() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let mut expected = Totals::default();
    for i in 1..=120 {
        if i % 5 == 0 {
            c.expense = ExpenseId::generate();
            let (doc, approval) = c.approved("행사비");
            b.ledger
                .reserve(
                    b.line,
                    Resolution {
                        expense: c.expense,
                        approval,
                    },
                    &doc,
                    won(10_000),
                )
                .unwrap();
            b.ledger
                .post(
                    posting(&c, day(4), 2),
                    Transaction::Expense {
                        settlement: c.settlement(&[c.confirmed()]),
                        document: &doc,
                        costs: &[(b.cost, won(10_000))],
                        paid_from: b.bank,
                        variance_reason: "",
                    },
                )
                .unwrap();
            expected.expenses += 10_000;
        } else {
            let n = i * 101 + 1;
            b.income(&c, day(1), n);
            expected.income += i128::from(n);
        }
        assert_eq!(b.ledger.totals_at(day(31)), expected);
        assert_eq!(
            b.ledger.balance_at(b.bank, day(31)),
            expected.income - expected.expenses
        );
    }
    assert_eq!(b.ledger.budget(b.line).unwrap().available(), won(60_000));
    assert_eq!(b.ledger.verify(None).unwrap().seq, 120);
    let mut copy = b.ledger.records().to_vec();
    copy[74].lines[0].debit = won(10_001);
    assert_eq!(
        verify_chain(c.lead.org_id, &copy, None).unwrap_err().seq,
        75
    );
}

#[test]
fn imported_rows_must_preserve_parent_ids_and_exact_reversal_amounts() {
    let c = Council::new();
    let mut b = Books::new(&c);
    let original = b.income(&c, day(1), 3_000);
    b.ledger
        .post(posting(&c, day(2), 2), Transaction::Reversal { original })
        .unwrap();
    let mut rows = b.ledger.records().to_vec();
    rows[1].lines[0].entry_id = original;
    let invalid = verify_chain(c.chair.org_id, &rows, None).unwrap_err();
    assert_eq!(
        invalid,
        ChainError {
            seq: 2,
            issue: ChainIssue::InvalidEntry
        }
    );
    let mut rows = b.ledger.records().to_vec();
    rows[1].lines[0].credit = won(2_999);
    rows[1].lines[1].debit = won(2_999);
    let invalid = verify_chain(c.chair.org_id, &rows, None).unwrap_err();
    assert_eq!(
        invalid,
        ChainError {
            seq: 2,
            issue: ChainIssue::Reversal
        }
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]
    #[test]
    fn each_generated_posting_and_reversal_preserves_balances(
        rows in proptest::collection::vec((1i64..=1_000_000, 1u8..=30, proptest::bool::ANY), 48..=64)
    ) {
        let c = Council::new();
        let mut b = Books::new(&c);
        let mut expected = 0_i128;
        let mut seq = 0;
        for (amount, date, reverse) in rows {
            let original = b.income(&c, day(date), amount);
            expected += i128::from(amount);
            seq += 1;
            if reverse {
                b.ledger.post(posting(&c, day(31), 2), Transaction::Reversal { original }).unwrap();
                expected -= i128::from(amount);
                seq += 1;
            }
            proptest::prop_assert_eq!(b.ledger.balance_at(b.bank, day(31)), expected);
            proptest::prop_assert_eq!(b.ledger.totals_at(day(31)).income, expected);
        }
        proptest::prop_assert_eq!(b.ledger.verify(None).unwrap().seq, seq);
    }
}

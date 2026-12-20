use super::*;

pub(super) struct Books {
    pub ledger: Ledger,
    pub bank: AccountId,
    pub fees: AccountId,
    pub cost: AccountId,
    second_cost: AccountId,
    pub line: BudgetLineId,
}

impl Books {
    pub fn new(c: &Council) -> Self {
        let mut ledger = Ledger::new(c.lead.org_id);
        let [bank, fees, cost, second_cost] = std::array::from_fn(|_| AccountId::generate());
        for (id, kind) in [
            (bank, AccountKind::Asset),
            (fees, AccountKind::Income),
            (cost, AccountKind::Expense),
            (second_cost, AccountKind::Expense),
        ] {
            ledger.register_account(id, kind).unwrap();
        }
        let line = BudgetLineId::generate();
        ledger
            .register_budget(
                line,
                c.lead.term_id,
                c.lead.department_id.unwrap(),
                won(300_000),
            )
            .unwrap();
        Self {
            ledger,
            bank,
            fees,
            cost,
            second_cost,
            line,
        }
    }

    pub fn income(&mut self, c: &Council, date: Date, n: i64) -> JournalEntryId {
        self.ledger
            .post(
                posting(c, date, 2),
                Transaction::Income {
                    source: self.fees,
                    deposit: self.bank,
                    amount: won(n),
                },
            )
            .unwrap()
            .id
    }

    fn reserve(
        &mut self,
        c: &Council,
        doc: &Document,
        approval: ApprovalRef,
        n: i64,
    ) -> Result<(), Error> {
        self.ledger.reserve(
            self.line,
            Resolution {
                expense: c.expense,
                approval,
            },
            doc,
            won(n),
        )
    }

    fn balances(&self) -> (i64, i64, i64) {
        let line = self.ledger.budget(self.line).unwrap();
        assert_eq!(line.assigned(), won(300_000));
        (
            line.spent().won(),
            line.reserved().won(),
            line.available().won(),
        )
    }
}

pub(super) fn posting(c: &Council, date: Date, count: usize) -> Posting<'_> {
    Posting {
        id: JournalEntryId::generate(),
        line_ids: (0..count).map(|_| JournalLineId::generate()).collect(),
        date,
        description: "체육대회",
        actor: &c.cashier,
        book: &c.book,
    }
}

#[test]
fn reserve_settle_close_and_reverse_without_rewriting_december() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let (doc, approval) = c.approved("행사비");
    b.income(&c, day(1), 150_000);
    b.reserve(&c, &doc, approval, 12_000).unwrap();
    assert_eq!(b.balances(), (0, 12_000, 288_000));
    let rs = [c.confirmed()];
    let costs = [(b.cost, won(7_500)), (b.second_cost, won(2_500))];
    let pay = || Transaction::Expense {
        settlement: c.settlement(&rs),
        document: &doc,
        costs: &costs,
        paid_from: b.bank,
        variance_reason: "단체 할인",
    };
    let original = b
        .ledger
        .post(posting(&c, day(4), 3), pay())
        .unwrap()
        .clone();
    assert_eq!(original.seq, 2);
    assert_eq!(original.expense_id, Some(c.expense));
    assert_eq!(original.created_by, c.cashier.user_id);
    assert_eq!(original.lines.len(), 3);
    assert_eq!(
        original
            .lines
            .iter()
            .filter(|l| l.budget_line_id == Some(b.line))
            .count(),
        2
    );
    assert_eq!(b.ledger.balance_at(b.bank, day(4)), 140_000);
    assert_eq!(b.balances(), (10_000, 0, 290_000));
    assert_eq!(
        b.ledger.post(posting(&c, day(5), 3), pay()),
        Err(Error::NotReserved)
    );
    b.ledger.lock_month(2026, Month::December);
    let undo = || Transaction::Reversal {
        original: original.id,
    };
    assert_eq!(
        b.ledger.post(posting(&c, day(31), 3), undo()),
        Err(Error::ClosedPeriod)
    );
    assert_eq!(b.balances(), (10_000, 0, 290_000));
    let next = day(31).next_day().unwrap();
    let mut fix = posting(&c, next, 3);
    fix.description = "중복 이체 정정";
    let reversal = b.ledger.post(fix, undo()).unwrap().clone();
    assert_eq!(reversal.reverses_entry_id, Some(original.id));
    assert_eq!(reversal.expense_id, Some(c.expense));
    assert_eq!(reversal.description, "중복 이체 정정");
    for line in &original.lines {
        let other = reversal
            .lines
            .iter()
            .find(|l| l.account_id == line.account_id)
            .unwrap();
        assert_ne!(other.id, line.id);
        assert_eq!(
            (other.debit, other.credit, other.budget_line_id),
            (line.credit, line.debit, line.budget_line_id)
        );
    }
    assert_eq!(b.ledger.reversed_by(original.id), Some(reversal.id));
    assert_eq!(b.ledger.records()[1], original);
    assert_eq!(b.ledger.balance_at(b.bank, day(31)), 140_000);
    assert_eq!(
        b.ledger.totals_at(day(31)),
        Totals {
            income: 150_000,
            expenses: 10_000
        }
    );
    assert_eq!(b.ledger.balance_at(b.bank, next), 150_000);
    assert_eq!(b.ledger.totals_at(next).expenses, 0);
    assert_eq!(b.balances(), (0, 0, 300_000));
    assert_eq!(
        b.ledger.post(posting(&c, next, 3), undo()),
        Err(Error::InvalidReversal)
    );
    assert_eq!(
        b.ledger.post(
            posting(&c, next, 3),
            Transaction::Reversal {
                original: reversal.id
            }
        ),
        Err(Error::InvalidReversal)
    );
    assert_eq!(b.ledger.verify(None).unwrap().seq, 3);
}

#[test]
fn failed_postings_leave_reservations_and_sequence_untouched() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let (mut doc, approval) = c.submit(c.lead, "결의");
    c.approve(&mut doc, approval, c.chair);
    assert_eq!(
        b.reserve(&c, &doc, approval, 15_000),
        Err(Error::Unapproved)
    );
    assert_eq!(b.balances(), (0, 0, 300_000));
    c.approve(&mut doc, approval, c.vice);
    b.reserve(&c, &doc, approval, 15_000).unwrap();
    let (other, _) = c.approved("다른 건");
    let rs = [c.confirmed()];
    let pending = [c.pending()];
    let costs = [(b.cost, won(10_000))];
    let wrong = [(b.cost, won(9_999))];
    let not_cost = [(b.fees, won(10_000))];
    let mut duplicate = posting(&c, day(4), 2);
    duplicate.line_ids[1] = duplicate.line_ids[0];
    let post = || posting(&c, day(4), 2);
    b.ledger.lock_month(2027, Month::January);
    for (p, d, receipts, split, reason, error) in [
        (post(), &doc, &rs, &costs, "", Error::ReasonRequired),
        (post(), &other, &rs, &costs, "할인", Error::Unapproved),
        (
            post(),
            &doc,
            &pending,
            &costs,
            "할인",
            Error::MissingOriginal,
        ),
        (post(), &doc, &rs, &wrong, "할인", Error::AmountMismatch),
        (post(), &doc, &rs, &not_cost, "할인", Error::InvalidAccount),
        (duplicate, &doc, &rs, &costs, "할인", Error::Duplicate),
        (
            Posting {
                actor: &c.vice,
                ..post()
            },
            &doc,
            &rs,
            &costs,
            "할인",
            Error::Forbidden,
        ),
        (
            posting(&c, day(31).next_day().unwrap(), 2),
            &doc,
            &rs,
            &costs,
            "할인",
            Error::ClosedPeriod,
        ),
    ] {
        assert_eq!(
            b.ledger.post(
                p,
                Transaction::Expense {
                    settlement: c.settlement(receipts),
                    document: d,
                    costs: split,
                    paid_from: b.bank,
                    variance_reason: reason,
                }
            ),
            Err(error)
        );
        assert_eq!(b.balances(), (0, 15_000, 285_000));
        assert!(b.ledger.records().is_empty());
    }
    assert_eq!(b.income(&c, day(1), 10_000), b.ledger.records()[0].id);
    assert_eq!(b.ledger.records()[0].seq, 1);
}

#[test]
fn only_a_separate_approved_supplement_increases_the_limit() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let (doc, approval) = c.approved("결의");
    b.reserve(&c, &doc, approval, 8_000).unwrap();
    let (mut extra, supplement) = c.submit(c.lead, "추가 결재");
    let binding = Resolution {
        expense: c.expense,
        approval: supplement,
    };
    let rs = [c.confirmed()];
    let costs = [(b.cost, won(10_000))];
    let settlement = c.settlement(&rs);
    let pay = |reason| Transaction::Expense {
        settlement,
        document: &doc,
        costs: &costs,
        paid_from: b.bank,
        variance_reason: reason,
    };
    assert_eq!(
        b.ledger.post(posting(&c, day(4), 2), pay("단가 인상")),
        Err(Error::ExtraApprovalRequired)
    );
    assert_eq!(
        b.ledger.supplement(
            Resolution {
                approval,
                ..binding
            },
            &doc,
            won(2_000)
        ),
        Err(Error::Duplicate)
    );
    c.approve(&mut extra, supplement, c.chair);
    assert_eq!(
        b.ledger.supplement(binding, &extra, won(2_000)),
        Err(Error::Unapproved)
    );
    c.approve(&mut extra, supplement, c.vice);
    assert_eq!(
        b.ledger.supplement(binding, &extra, won(300_000)),
        Err(Error::OverBudget)
    );
    assert_eq!(b.balances(), (0, 8_000, 292_000));
    b.ledger.supplement(binding, &extra, won(2_000)).unwrap();
    assert_eq!(
        b.ledger.supplement(binding, &extra, won(2_000)),
        Err(Error::Duplicate)
    );
    assert_eq!(b.balances(), (0, 10_000, 290_000));
    assert_eq!(
        b.ledger.post(posting(&c, day(4), 2), pay(" ")),
        Err(Error::ReasonRequired)
    );
    b.ledger
        .post(posting(&c, day(4), 2), pay("단가 인상"))
        .unwrap();
    assert_eq!(b.balances(), (10_000, 0, 290_000));
    assert_eq!(b.ledger.variance_reason(c.expense), Some("단가 인상"));
}

#[test]
fn income_and_reversal_validate_authority_account_types_ids_dates_and_reason() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let other = Council::new();
    let income = Transaction::Income {
        source: b.fees,
        deposit: b.bank,
        amount: won(1_250),
    };
    let post = || posting(&c, day(10), 2);
    assert_eq!(
        b.ledger.post(posting(&other, day(10), 2), income),
        Err(Error::Forbidden)
    );
    assert_eq!(
        b.ledger.post(posting(&c, day(10), 1), income),
        Err(Error::InvalidEntry)
    );
    for (source, deposit) in [
        (b.bank, b.fees),
        (b.cost, b.bank),
        (b.fees, AccountId::generate()),
    ] {
        assert_eq!(
            b.ledger.post(
                post(),
                Transaction::Income {
                    source,
                    deposit,
                    amount: won(10)
                }
            ),
            Err(Error::InvalidAccount)
        );
    }
    let first = b.ledger.post(post(), income).unwrap().clone();
    assert_eq!(
        b.ledger.post(
            Posting {
                id: first.id,
                ..post()
            },
            income
        ),
        Err(Error::Duplicate)
    );
    let mut repeated = post();
    repeated.line_ids[1] = first.lines[0].id;
    assert_eq!(b.ledger.post(repeated, income), Err(Error::Duplicate));
    let undo = Transaction::Reversal { original: first.id };
    assert_eq!(
        b.ledger.post(
            Posting {
                description: "  ",
                ..post()
            },
            undo
        ),
        Err(Error::ReasonRequired)
    );
    assert_eq!(
        b.ledger.post(posting(&c, day(9), 2), undo),
        Err(Error::InvalidReversal)
    );
    assert_eq!(
        b.ledger.post(
            post(),
            Transaction::Reversal {
                original: JournalEntryId::generate()
            }
        ),
        Err(Error::InvalidReversal)
    );
    c.book
        .schedule(DelegationId::generate(), &c.chair, &c.cashier, 1, 30)
        .unwrap();
    c.book.advance_to(1).unwrap();
    assert_eq!(
        b.ledger.post(posting(&c, day(11), 2), undo),
        Err(Error::Forbidden)
    );
    assert_eq!(
        b.ledger.post(posting(&c, day(11), 2), income),
        Err(Error::Forbidden)
    );
    c.book.advance_to(30).unwrap();
    let second = b.ledger.post(posting(&c, day(11), 2), undo).unwrap();
    assert_eq!(second.created_at_micros, 30_000_000);
    assert_eq!(b.ledger.balance_at(b.bank, day(10)), 1_250);
    assert_eq!(b.ledger.balance_at(b.bank, day(11)), 0);
    assert_eq!(b.ledger.totals_at(day(11)), Totals::default());
    assert_eq!(b.ledger.verify(None).unwrap().seq, 2);
}

#[test]
fn a_former_delegate_cannot_post_or_reverse_the_expense_they_signed() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let (mut doc, approval) = c.submit(c.lead, "지출 결의");
    let id = DelegationId::generate();
    c.book.schedule(id, &c.chair, &c.cashier, 1, 10).unwrap();
    c.book.advance_to(1).unwrap();
    doc.decide_as_delegate(
        &c.book,
        id,
        &c.cashier,
        approval.target,
        false,
        Decision::Approve,
    )
    .unwrap();
    c.approve(&mut doc, approval, c.vice);
    b.reserve(&c, &doc, approval, 10_000).unwrap();
    c.book.advance_to(10).unwrap();
    let rs = [c.confirmed()];
    let pay = Transaction::Expense {
        settlement: c.settlement(&rs),
        document: &doc,
        costs: &[(b.cost, won(10_000))],
        paid_from: b.bank,
        variance_reason: "",
    };
    let first = || posting(&c, day(10), 2);
    let second = || Posting {
        actor: &c.second,
        ..first()
    };
    assert_eq!(b.ledger.post(first(), pay), Err(Error::Forbidden));
    let original = b.ledger.post(second(), pay).unwrap().id;
    let undo = Transaction::Reversal { original };
    assert_eq!(b.ledger.post(first(), undo), Err(Error::Forbidden));
    assert_eq!(b.balances(), (10_000, 0, 290_000));
    b.ledger.post(second(), undo).unwrap();
    assert_eq!(b.balances(), (0, 0, 300_000));
}

#[test]
fn reservations_are_scoped_to_an_approved_document_term_and_department() {
    let mut c = Council::new();
    let mut b = Books::new(&c);
    let (doc, approval) = c.approved("결의");
    let resolution = Resolution {
        expense: c.expense,
        approval,
    };
    for (term, department, error) in [
        (
            TermId::generate(),
            c.lead.department_id.unwrap(),
            Error::Unapproved,
        ),
        (
            c.lead.term_id,
            c.other.department_id.unwrap(),
            Error::InvalidBudget,
        ),
    ] {
        let line = BudgetLineId::generate();
        b.ledger
            .register_budget(line, term, department, won(300_000))
            .unwrap();
        assert_eq!(b.ledger.reserve(line, resolution, &doc, won(1)), Err(error));
        assert_eq!(b.ledger.budget(line).unwrap().reserved(), Money::ZERO);
    }
    b.reserve(&c, &doc, approval, 180_000).unwrap();
    c.expense = ExpenseId::generate();
    assert_eq!(b.reserve(&c, &doc, approval, 1), Err(Error::Duplicate));
    let (next, other) = c.approved("두 번째 결의");
    assert_eq!(b.reserve(&c, &next, other, 180_000), Err(Error::OverBudget));
    assert_eq!(b.balances(), (0, 180_000, 120_000));
    assert_eq!(
        b.ledger.register_account(b.fees, AccountKind::Asset),
        Err(Error::Duplicate)
    );
}

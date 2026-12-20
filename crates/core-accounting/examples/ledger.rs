//! A local demonstration using fictitious members and a synthetic receipt.
use core_accounting::{
    AccountKind, ApprovalRef, Details, Error, Ledger, Original, Posting, Receipt, Resolution,
    Settlement, Transaction, Upload, verify_chain,
};
use core_approval::{ApprovalError, Decision, Delegations, Document, Draft};
use core_types::{
    AccountId, BudgetLineId, DepartmentId, DocumentId, DocumentVersionId, ExpenseId, FileVersionId,
    JournalEntryId, JournalLineId, Member, Money, OrgId, ReceiptId, Role, TermId, UserId,
};
use time::{Date, Month};

fn approve(
    book: &mut Delegations,
    lead: Member,
    officers: [Member; 2],
) -> Result<(Document, Resolution), ApprovalError> {
    let mut doc = Document::new(
        DocumentId::generate(),
        &lead,
        Draft {
            title: "체육대회 지출 결의".into(),
            body: "생수 구입 12,000원".into(),
            department_id: lead.department_id,
            ..Draft::default()
        },
    )?;
    let target = doc.submit(book, &lead, DocumentVersionId::generate())?;
    for officer in officers {
        doc.decide(book, &officer, target, false, Decision::Approve)?;
    }
    let approval = ApprovalRef {
        document: doc.id(),
        target,
    };
    Ok((
        doc,
        Resolution {
            expense: ExpenseId::generate(),
            approval,
        },
    ))
}

fn post<'a>(
    book: &'a Delegations,
    actor: &'a Member,
    date: Date,
    description: &'a str,
) -> Posting<'a> {
    Posting {
        id: JournalEntryId::generate(),
        line_ids: vec![JournalLineId::generate(), JournalLineId::generate()],
        date,
        description,
        actor,
        book,
    }
}

fn main() -> Result<(), Error> {
    let org = OrgId::generate();
    let term = TermId::generate();
    let department = DepartmentId::generate();
    let member = |role, department_id| Member {
        org_id: org,
        term_id: term,
        user_id: UserId::generate(),
        role,
        department_id,
        archived: false,
    };
    let lead = member(Role::DeptLead, Some(department));
    let chair = member(Role::President, None);
    let vice = member(Role::VicePresident, None);
    let cashier = member(Role::Treasurer, Some(DepartmentId::generate()));
    let date =
        Date::from_calendar_date(2026, Month::December, 31).map_err(|_| Error::InvalidDetails)?;
    let next = date.next_day().ok_or(Error::Overflow)?;
    let mut book = Delegations::new(
        org,
        term,
        date.midnight().assume_utc().unix_timestamp() as u64,
    );
    book.replace_roster(&[lead, chair, vice, cashier])
        .map_err(|_| Error::Forbidden)?;
    let (doc, resolution) =
        approve(&mut book, lead, [chair, vice]).map_err(|_| Error::Unapproved)?;

    let mut ledger = Ledger::new(org);
    let [bank, fees, event] = std::array::from_fn(|_| AccountId::generate());
    ledger.register_account(bank, AccountKind::Asset)?;
    ledger.register_account(fees, AccountKind::Income)?;
    ledger.register_account(event, AccountKind::Expense)?;
    let line = BudgetLineId::generate();
    let won = |amount| Money::new(amount).map_err(|_| Error::InvalidDetails);
    ledger.register_budget(line, term, department, won(30_000)?)?;
    ledger.post(
        post(&book, &cashier, date, "학생회비"),
        Transaction::Income {
            source: fees,
            deposit: bank,
            amount: won(100_000)?,
        },
    )?;
    ledger.reserve(line, resolution, &doc, won(12_000)?)?;
    let show = |ledger: &Ledger, date, action: &str| -> Result<(), Error> {
        let budget = ledger.budget(line).ok_or(Error::InvalidBudget)?;
        println!(
            "{date} {action}  통장 {}원 · 예약 {}원 · 집행 {}원 · 가용 {}원",
            ledger.balance_at(bank, date),
            budget.reserved().won(),
            budget.spent().won(),
            budget.available().won()
        );
        Ok(())
    };
    show(&ledger, date, "결의 승인")?;

    let actual = won(10_000)?;
    let mut receipt = Receipt::capture(
        Upload {
            id: ReceiptId::generate(),
            expense: resolution.expense,
            file: FileVersionId::generate(),
            spender: lead.user_id,
            serial: 1,
            captured_on: date,
            kind: Original::Photo {
                all_corners: true,
                sharp: true,
            },
        },
        &lead,
        b"synthetic example receipt",
    )?;
    receipt.verify_details(Details {
        spent_on: date,
        vendor: "교내 매점".into(),
        amount: actual,
    })?;
    receipt.submit_paper(&receipt.number())?;
    receipt.confirm(&book, &cashier, "학생회실 1권")?;
    let original = ledger
        .post(
            post(&book, &cashier, date, "생수 구입"),
            Transaction::Expense {
                settlement: Settlement {
                    expense: resolution.expense,
                    actual,
                    receipts: &[receipt],
                },
                document: &doc,
                costs: &[(event, actual)],
                paid_from: bank,
                variance_reason: "단체 할인",
            },
        )?
        .id;
    show(&ledger, date, "지출 확정")?;
    let seal = ledger.verify(None).map_err(|_| Error::InvalidEntry)?;
    ledger.lock_month(2026, Month::December);
    book.advance_to(book.now() + 86_400)
        .map_err(|_| Error::InvalidDetails)?;
    ledger.post(
        post(&book, &cashier, next, "주문 취소로 전액 환불"),
        Transaction::Reversal { original },
    )?;
    show(&ledger, next, "정정 반영")?;
    let verified = ledger.verify(Some(seal)).map_err(|_| Error::InvalidEntry)?;
    println!(
        "12월 말 통장 {}원 · 마감 봉인본 대조 정상 · 전표 {}건",
        ledger.balance_at(bank, date),
        verified.seq
    );

    let mut copy = ledger.records().to_vec();
    copy[1].description.push_str(" (사본 변경)");
    let mismatch = verify_chain(org, &copy, Some(seal))
        .err()
        .ok_or(Error::InvalidEntry)?;
    println!("사본 검사 결과 {}번 전표부터 불일치", mismatch.seq);
    Ok(())
}

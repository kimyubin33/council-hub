//! PLAN 5.6–5.7. All actors, dates and file contents are synthetic.
#![allow(clippy::unwrap_used)]

use core_accounting::*;
use core_approval::{ApprovalError, Decision, Delegations, Document, Draft};
use core_types::*;
use time::{Date, Month};

#[path = "cases/approval.rs"]
mod approval;
#[path = "cases/archive.rs"]
mod archive;
#[path = "cases/chain.rs"]
mod chain;
#[path = "cases/evidence.rs"]
mod evidence;
#[path = "cases/journal.rs"]
mod journal;
#[path = "cases/ledger.rs"]
mod ledger;
#[path = "cases/properties.rs"]
mod properties;

fn won(n: i64) -> Money {
    Money::new(n).unwrap()
}

fn day(n: u8) -> Date {
    Date::from_calendar_date(2026, Month::December, n).unwrap()
}

struct Council {
    chair: Member,
    vice: Member,
    lead: Member,
    other: Member,
    cashier: Member,
    second: Member,
    book: Delegations,
    expense: ExpenseId,
}

impl Council {
    fn new() -> Self {
        let org_id = OrgId::generate();
        let term_id = TermId::generate();
        let member = |role, department_id| Member {
            org_id,
            term_id,
            role,
            department_id,
            user_id: UserId::generate(),
            archived: false,
        };
        let chair = member(Role::President, None);
        let vice = member(Role::VicePresident, None);
        let lead = member(Role::DeptLead, Some(DepartmentId::generate()));
        let other = member(Role::DeptLead, Some(DepartmentId::generate()));
        let finance = Some(DepartmentId::generate());
        let cashier = member(Role::Treasurer, finance);
        let second = member(Role::Treasurer, finance);
        let mut book = Delegations::new(org_id, term_id, 0);
        book.replace_roster(&[chair, vice, lead, other, cashier, second])
            .unwrap();
        Self {
            chair,
            vice,
            lead,
            other,
            cashier,
            second,
            book,
            expense: ExpenseId::generate(),
        }
    }

    fn submit(&self, author: Member, title: &str) -> (Document, ApprovalRef) {
        let mut doc = Document::new(
            DocumentId::generate(),
            &author,
            Draft {
                title: title.into(),
                body: "체육대회 생수 10,000원".into(),
                department_id: self.lead.department_id,
                ..Draft::default()
            },
        )
        .unwrap();
        let target = doc
            .submit(&self.book, &author, DocumentVersionId::generate())
            .unwrap();
        let binding = ApprovalRef {
            document: doc.id(),
            target,
        };
        (doc, binding)
    }

    fn approve(
        &mut self,
        doc: &mut Document,
        binding: ApprovalRef,
        actor: Member,
    ) -> DocumentStatus {
        doc.decide(
            &mut self.book,
            &actor,
            binding.target,
            false,
            Decision::Approve,
        )
        .unwrap()
    }

    fn approved(&mut self, title: &str) -> (Document, ApprovalRef) {
        let (mut doc, binding) = self.submit(self.lead, title);
        self.approve(&mut doc, binding, self.chair);
        assert_eq!(
            self.approve(&mut doc, binding, self.vice),
            DocumentStatus::Approved
        );
        (doc, binding)
    }

    fn upload(&self) -> Upload {
        Upload {
            id: ReceiptId::generate(),
            expense: self.expense,
            file: FileVersionId::generate(),
            spender: self.lead.user_id,
            serial: 147,
            captured_on: day(4),
            kind: Original::Photo {
                all_corners: true,
                sharp: true,
            },
        }
    }

    fn capture(&self) -> Receipt {
        Receipt::capture(self.upload(), &self.lead, b"unchanged original").unwrap()
    }

    fn pending(&self) -> Receipt {
        let mut r = self.capture();
        r.verify_details(details()).unwrap();
        r
    }

    fn confirmed(&self) -> Receipt {
        let mut r = self.pending();
        r.submit_paper("2026-0147").unwrap();
        r.confirm(&self.book, &self.cashier, "2026-2 증빙철 3권")
            .unwrap();
        r
    }

    fn settlement<'a>(&self, receipts: &'a [Receipt]) -> Settlement<'a> {
        Settlement {
            expense: self.expense,
            actual: won(10_000),
            receipts,
        }
    }

    fn post(
        &self,
        doc: &Document,
        binding: ApprovalRef,
        actor: Member,
        receipts: &[Receipt],
    ) -> Result<(), Error> {
        let resolution = Resolution {
            expense: self.expense,
            approval: binding,
        };
        self.settlement(receipts)
            .check_posting(&self.book, &actor, resolution, doc)
    }
}

fn details() -> Details {
    Details {
        spent_on: day(1),
        vendor: "학생매점".into(),
        amount: won(10_000),
    }
}

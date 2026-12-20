use super::*;

#[test]
fn no_signature_one_signature_or_rejection_cannot_authorize_an_expense() {
    let mut c = Council::new();
    let receipts = [c.confirmed()];
    let (mut doc, binding) = c.submit(c.lead, "지출 결의");
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Unapproved)
    );
    assert_eq!(
        c.approve(&mut doc, binding, c.chair),
        DocumentStatus::InReview
    );
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Unapproved)
    );
    doc.decide(
        &mut c.book,
        &c.vice,
        binding.target,
        false,
        Decision::Reject("실제 사용 내역을 확인해 주세요"),
    )
    .unwrap();
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Unapproved)
    );
}

#[test]
fn approval_must_match_the_bound_document_version_round_and_council() {
    let mut c = Council::new();
    let receipts = [c.confirmed()];
    let (doc, binding) = c.approved("지출 결의");
    c.post(&doc, binding, c.cashier, &receipts).unwrap();
    let unrelated = Resolution {
        expense: ExpenseId::generate(),
        approval: binding,
    };
    assert_eq!(
        c.settlement(&receipts)
            .check_posting(&c.book, &c.cashier, unrelated, &doc),
        Err(Error::WrongExpense)
    );
    let mut version = binding;
    version.target.version = DocumentVersionId::generate();
    let mut round = binding;
    round.target.round += 1;
    for stale in [
        version,
        round,
        ApprovalRef {
            document: DocumentId::generate(),
            ..binding
        },
    ] {
        assert_eq!(
            c.post(&doc, stale, c.cashier, &receipts),
            Err(Error::Unapproved)
        );
    }
    let (foreign_doc, foreign) = Council::new().approved("지출 결의");
    assert_eq!(
        c.post(&foreign_doc, foreign, c.cashier, &receipts),
        Err(Error::Unapproved)
    );
    for actor in [
        c.lead,
        c.chair,
        Member {
            archived: true,
            ..c.cashier
        },
        Council::new().cashier,
    ] {
        assert_eq!(
            c.post(&doc, binding, actor, &receipts),
            Err(Error::Forbidden)
        );
    }
}

#[test]
fn chair_cannot_self_approve_or_use_an_unrelated_lead() {
    let mut c = Council::new();
    let (mut doc, binding) = c.submit(c.chair, "지출 결의");
    for (actor, conflict) in [(c.chair, false), (c.other, false), (c.lead, true)] {
        assert_eq!(
            doc.decide(
                &mut c.book,
                &actor,
                binding.target,
                conflict,
                Decision::Approve
            ),
            Err(ApprovalError::Forbidden)
        );
    }
    let receipts = [c.confirmed()];
    c.approve(&mut doc, binding, c.vice);
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Unapproved)
    );
    c.approve(&mut doc, binding, c.lead);
    c.post(&doc, binding, c.cashier, &receipts).unwrap();
}

#[test]
fn consent_requires_seven_full_days_without_a_response() {
    const WEEK: u64 = 7 * 86_400;
    let mut c = Council::new();
    let (doc, _) = c.submit(c.lead, "지출 결의");
    let id = DelegationId::generate();
    c.book.advance_to(WEEK - 1).unwrap();
    assert_eq!(
        c.book
            .propose(id, &c.vice, &c.chair, &c.cashier, &doc, WEEK + 100),
        Err(ApprovalError::TooEarly)
    );
    assert!(c.book.entries().is_empty());
    c.book.advance_to(WEEK).unwrap();
    c.book
        .propose(id, &c.vice, &c.chair, &c.cashier, &doc, WEEK + 100)
        .unwrap();
    assert!(c.book.active().is_none());
}

#[test]
fn only_the_named_deputy_can_sign_and_they_cannot_post_the_same_expense_after_return() {
    let mut c = Council::new();
    let receipts = [c.confirmed()];
    let (ordinary, earlier) = c.approved("기존 결의");
    let (mut doc, binding) = c.submit(c.lead, "지출 결의");
    let id = DelegationId::generate();
    c.book.schedule(id, &c.chair, &c.cashier, 10, 20).unwrap();
    assert_eq!(
        doc.decide_as_delegate(
            &c.book,
            id,
            &c.cashier,
            binding.target,
            false,
            Decision::Approve
        ),
        Err(ApprovalError::InactiveDelegation)
    );
    c.book.advance_to(10).unwrap();
    assert_eq!(
        c.post(&ordinary, earlier, c.cashier, &receipts),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.decide_as_delegate(
            &c.book,
            id,
            &c.second,
            binding.target,
            false,
            Decision::Approve
        ),
        Err(ApprovalError::Forbidden)
    );
    doc.decide_as_delegate(
        &c.book,
        id,
        &c.cashier,
        binding.target,
        false,
        Decision::Approve,
    )
    .unwrap();
    c.approve(&mut doc, binding, c.vice);
    c.post(&doc, binding, c.second, &receipts).unwrap();
    c.book.advance_to(20).unwrap();
    assert_eq!(
        doc.decide_as_delegate(
            &c.book,
            id,
            &c.cashier,
            binding.target,
            false,
            Decision::Approve
        ),
        Err(ApprovalError::InactiveDelegation)
    );
    c.post(&ordinary, earlier, c.cashier, &receipts).unwrap();
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Forbidden)
    );
}

//! Seven days of silence, consent, a delegated decision, and return to duty.
use core_approval::{ApprovalError, Decision, Delegations, Document, Draft, WaitStatus};
use core_types::{
    DelegationId, DepartmentId, DocumentId, DocumentStatus, DocumentVersionId, Member, OrgId, Role,
    TermId, UserId,
};

const DAY: u64 = 86_400;

fn main() -> Result<(), ApprovalError> {
    let org_id = OrgId::generate();
    let term_id = TermId::generate();
    let member = |role, department_id| Member {
        org_id,
        term_id,
        role,
        department_id,
        archived: false,
        user_id: UserId::generate(),
    };
    let president = member(Role::President, None);
    let vice = member(Role::VicePresident, None);
    let mut leads = Vec::new();
    for role in [
        Role::Treasurer,
        Role::DeptLead,
        Role::DeptLead,
        Role::DeptLead,
    ] {
        let dept = Some(DepartmentId::generate());
        leads.extend([member(role, dept), member(role, dept)]);
    }
    let deputy = &leads[0];
    let author = &leads[2];
    let mut roster = vec![president, vice];
    roster.extend_from_slice(&leads);

    let mut book = Delegations::new(org_id, term_id, 0);
    book.replace_roster(&roster)?;
    let mut doc = Document::new(
        DocumentId::generate(),
        author,
        Draft {
            title: "체육대회 계획안".into(),
            body: "운동장에서 오전 10시 개회".into(),
            department_id: author.department_id,
            files: vec![],
        },
    )?;
    let target = doc.submit(&book, author, DocumentVersionId::generate())?;
    println!("기획부장이 체육대회 계획안을 제출했습니다.");
    for day in [3, 7] {
        book.advance_to(day * DAY)?;
        let result = match book.wait_status(&doc, &president)? {
            WaitStatus::Waiting => "응답 대기",
            WaitStatus::ReminderDue => "재알림 대상",
            WaitStatus::ConsentAvailable => "대행 동의 절차 개시 가능",
        };
        println!("학회장 무응답 {day}일  ·  {result}");
    }
    let id = DelegationId::generate();
    book.propose(id, &vice, &president, deputy, &doc, 14 * DAY)?;
    book.consent(id, &vice, &doc)?;
    let required = book
        .get(id)
        .ok_or(ApprovalError::InactiveDelegation)?
        .required_leads;
    for (i, who) in leads.iter().skip(1).take(required).enumerate() {
        book.consent(id, who, &doc)?;
        let status = if book.active().is_some() {
            "대행 시작"
        } else {
            "동의 수집 중"
        };
        println!("부학회장 동의 + 부장 {}명 동의  ·  {status}", i + 1);
    }
    let ledger = |book: &Delegations| {
        if book.can_post_ledger(deputy, false) {
            "가능"
        } else {
            "불가"
        }
    };
    println!("대행 중 총무부장의 장부 기록  ·  {}", ledger(&book));
    let status = doc.decide_as_delegate(&book, id, deputy, target, false, Decision::Approve)?;
    if status == DocumentStatus::InReview {
        println!("총무부장이 학회장 대행으로 승인  ·  검토 중");
    }
    if doc.decide(&mut book, &vice, target, false, Decision::Approve)? == DocumentStatus::Approved {
        println!("부학회장이 별도로 승인  ·  통과");
    }
    book.advance_to(8 * DAY)?;
    book.on_login(&president)?;
    if book.active().is_none() {
        println!("8일째 학회장 로그인  ·  대행 종료");
    }
    println!("복귀 후 총무부장의 다른 건 장부 기록  ·  {}", ledger(&book));
    Ok(())
}

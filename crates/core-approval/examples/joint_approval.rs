//! Run the rejection and resubmission scenario without a server or database.
use core_approval::{ApprovalError, Decision, Document, Draft};
use core_types::{
    ApprovalDecision, DepartmentId, DocumentId, DocumentStatus, DocumentVersionId, Member, OrgId,
    Role, TermId, UserId,
};

fn show(doc: &Document, action: &str) {
    let Some(version) = doc.versions().last() else {
        return;
    };
    let status = match doc.status() {
        DocumentStatus::Draft => "작성 중",
        DocumentStatus::InReview => "검토 중",
        DocumentStatus::Rejected => "반려",
        DocumentStatus::Approved => "통과",
    };
    let approved = version
        .review
        .steps
        .iter()
        .filter(|s| s.decision == ApprovalDecision::Approved)
        .count();
    println!(
        "v{}  {action}  →  {status}  (승인 {approved}/2)",
        version.number
    );
}

fn main() -> Result<(), ApprovalError> {
    let department = DepartmentId::generate();
    let author = Member {
        org_id: OrgId::generate(),
        term_id: TermId::generate(),
        user_id: UserId::generate(),
        role: Role::DeptLead,
        department_id: Some(department),
        archived: false,
    };
    let mut book = core_approval::Delegations::new(author.org_id, author.term_id, 0);
    let officer = |role| Member {
        role,
        user_id: UserId::generate(),
        department_id: None,
        ..author
    };
    let president = officer(Role::President);
    let vice = officer(Role::VicePresident);
    let mut draft = Draft {
        title: "체육대회 계획안".into(),
        body: "장소 미정".into(),
        department_id: Some(department),
        files: Vec::new(),
    };
    println!("{}", draft.title);
    let mut doc = Document::new(DocumentId::generate(), &author, draft.clone())?;
    let first = doc.submit(&book, &author, DocumentVersionId::generate())?;
    show(&doc, "기획부장 제출");
    doc.decide(&mut book, &president, first, false, Decision::Approve)?;
    show(&doc, "학회장 승인");
    doc.decide(
        &mut book,
        &vice,
        first,
        false,
        Decision::Reject("대관 일정을 확인하고 장소를 적어 주세요."),
    )?;
    show(&doc, "부학회장 반려");
    doc.revise(&author, first)?;
    draft.body = "교내 운동장 대관 확정, 오전 10시 개회".into();
    doc.edit(&author, draft)?;
    let second = doc.submit(&book, &author, DocumentVersionId::generate())?;
    show(&doc, "기획부장 수정 후 재제출");
    doc.decide(&mut book, &vice, second, false, Decision::Approve)?;
    show(&doc, "부학회장 승인");
    doc.decide(&mut book, &president, second, false, Decision::Approve)?;
    show(&doc, "학회장 재승인");
    for version in doc.versions() {
        println!("\nv{} 본문  {}", version.number, version.content.body);
        for reason in version
            .review
            .steps
            .iter()
            .filter_map(|s| s.reason.as_deref())
        {
            println!("반려 사유  {reason}");
        }
    }
    Ok(())
}

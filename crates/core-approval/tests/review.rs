//! PLAN 2.2, 4.2–4.3 and 19.7. No HTTP, DB, wall clock or client-supplied roles.
#![allow(clippy::unwrap_used)]

use DocumentStatus::{Approved, InReview, Rejected};
use core_approval::{ApprovalError as Error, Decision, Document, Draft, ReviewTarget};
use core_types::{
    ApprovalDecision, ApproverKind, DepartmentId, DocumentId, DocumentStatus, DocumentVersionId,
    FileVersionId, Member, OrgId, Role, TermId, UserId,
};

struct Team {
    book: core_approval::Delegations,
    lead: Member,
    president: Member,
    vice: Member,
    department: DepartmentId,
}

impl Team {
    fn new() -> Self {
        let department = DepartmentId::generate();
        let lead = Member {
            org_id: OrgId::generate(),
            term_id: TermId::generate(),
            user_id: UserId::generate(),
            role: Role::DeptLead,
            archived: false,
            department_id: Some(department),
        };
        let officer = |role| Member {
            role,
            user_id: UserId::generate(),
            department_id: None,
            ..lead
        };
        Self {
            book: core_approval::Delegations::new(lead.org_id, lead.term_id, 0),
            lead,
            president: officer(Role::President),
            vice: officer(Role::VicePresident),
            department,
        }
    }

    fn draft(&self) -> Draft {
        Draft {
            title: "체육대회 계획안".into(),
            body: "오전 단체 경기".into(),
            department_id: Some(self.department),
            files: vec![FileVersionId::generate()],
        }
    }

    fn submitted(&self, author: &Member) -> (Document, ReviewTarget) {
        let mut doc = Document::new(DocumentId::generate(), author, self.draft()).unwrap();
        let target = doc
            .submit(&self.book, author, DocumentVersionId::generate())
            .unwrap();
        (doc, target)
    }
}

const REASON: &str = "대관 일정을 다시 확인해 주세요.";

#[test]
fn only_the_administrator_requests_settings_and_both_officers_sign() {
    use core_approval::Matter;
    let mut t = Team::new();
    let admin = Member {
        role: Role::Admin,
        user_id: UserId::generate(),
        department_id: None,
        ..t.lead
    };
    assert_eq!(
        Document::new(DocumentId::generate(), &admin, t.draft()),
        Err(Error::Forbidden)
    );
    for member in [&t.president, &t.vice, &t.lead] {
        assert_eq!(
            Document::for_matter(
                DocumentId::generate(),
                member,
                Matter::SettingsChange,
                t.draft()
            ),
            Err(Error::Forbidden)
        );
    }
    let mut doc = Document::for_matter(
        DocumentId::generate(),
        &admin,
        Matter::SettingsChange,
        t.draft(),
    )
    .unwrap();
    let target = doc
        .submit(&t.book, &admin, DocumentVersionId::generate())
        .unwrap();
    assert_eq!(
        doc.pending_for(&t.book, &admin, target, false),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.president, target, false, Decision::Approve),
        Ok(InReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, target, false, Decision::Approve),
        Ok(Approved)
    );
}

#[test]
fn ordinary_submission_needs_both_officers_in_either_order() {
    let mut t = Team::new();
    for author in [
        t.lead,
        Member {
            role: Role::Treasurer,
            ..t.lead
        },
    ] {
        for (first, second) in [(t.president, t.vice), (t.vice, t.president)] {
            let (mut doc, key) = t.submitted(&author);
            assert_eq!(doc.status(), InReview);
            let review = &doc.versions()[0].review;
            assert_eq!(
                review.steps.each_ref().map(|s| s.kind),
                [ApproverKind::President, ApproverKind::VicePresident]
            );
            assert!(
                review
                    .steps
                    .iter()
                    .all(|s| s.decision == ApprovalDecision::Pending && s.reviewer.is_none())
            );
            assert_eq!(
                doc.decide(&mut t.book, &first, key, false, Decision::Approve),
                Ok(InReview)
            );
            assert_eq!(doc.status(), InReview);
            assert_eq!(
                doc.decide(&mut t.book, &second, key, false, Decision::Approve),
                Ok(Approved)
            );
            assert_eq!(doc.status(), Approved);
            let steps = &doc.versions()[0].review.steps;
            assert_eq!(steps[0].reviewer, Some(t.president.user_id));
            assert_eq!(steps[1].reviewer, Some(t.vice.user_id));
        }
    }
}

#[test]
fn one_person_cannot_repeat_change_or_fill_both_positions_after_a_role_change() {
    let mut t = Team::new();
    let (mut doc, key) = t.submitted(&t.lead);
    doc.decide(&mut t.book, &t.president, key, false, Decision::Approve)
        .unwrap();
    let saved = doc.clone();
    let promoted = Member {
        role: Role::VicePresident,
        ..t.president
    };
    let successor = Member {
        user_id: UserId::generate(),
        ..t.president
    };
    for actor in [t.president, promoted, successor] {
        for action in [Decision::Approve, Decision::Reject(REASON)] {
            assert_eq!(
                doc.decide(&mut t.book, &actor, key, false, action),
                Err(Error::AlreadyDecided)
            );
            assert_eq!(doc, saved);
        }
    }
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, key, false, Decision::Approve),
        Ok(Approved)
    );
}

#[test]
fn authors_cannot_decide_even_after_changing_roles() {
    let mut t = Team::new();
    for author in [t.lead, t.president, t.vice] {
        let (mut doc, key) = t.submitted(&author);
        let saved = doc.clone();
        for candidate in [
            author,
            Member {
                user_id: author.user_id,
                ..t.lead
            },
            Member {
                user_id: author.user_id,
                ..t.vice
            },
        ] {
            for action in [Decision::Approve, Decision::Reject(REASON)] {
                assert_eq!(
                    doc.decide(&mut t.book, &candidate, key, false, action),
                    Err(Error::Forbidden)
                );
                assert_eq!(doc, saved);
            }
        }
    }
}

#[test]
fn an_officer_submission_uses_the_other_officer_and_one_shared_department_position() {
    let mut t = Team::new();
    for (author, other, kind) in [
        (t.president, t.vice, ApproverKind::VicePresident),
        (t.vice, t.president, ApproverKind::President),
    ] {
        let second_lead = Member {
            user_id: UserId::generate(),
            ..t.lead
        };
        let (mut doc, key) = t.submitted(&author);
        assert_eq!(doc.pending_for(&t.book, &other, key, false), Ok(kind));
        for lead in [t.lead, second_lead] {
            assert_eq!(
                doc.pending_for(&t.book, &lead, key, false),
                Ok(ApproverKind::DeptLead)
            );
        }
        assert_eq!(
            doc.decide(&mut t.book, &second_lead, key, false, Decision::Approve),
            Ok(InReview)
        );
        assert_eq!(
            doc.decide(&mut t.book, &t.lead, key, false, Decision::Reject(REASON)),
            Err(Error::AlreadyDecided)
        );
        assert_eq!(
            doc.decide(&mut t.book, &other, key, false, Decision::Approve),
            Ok(Approved)
        );
        let (mut doc, key) = t.submitted(&author);
        assert_eq!(
            doc.decide(&mut t.book, &other, key, false, Decision::Approve),
            Ok(InReview)
        );
        assert_eq!(
            doc.decide(&mut t.book, &t.lead, key, false, Decision::Approve),
            Ok(Approved)
        );
    }
}

#[test]
fn treasurers_can_only_take_their_own_department_position_and_cannot_post_that_expense() {
    let mut t = Team::new();
    let treasurer = Member {
        role: Role::Treasurer,
        ..t.lead
    };
    let (mut doc, key) = t.submitted(&t.president);
    let unrelated = Member {
        department_id: Some(DepartmentId::generate()),
        ..treasurer
    };
    assert_eq!(
        doc.decide(&mut t.book, &unrelated, key, false, Decision::Approve),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.decide(&mut t.book, &treasurer, key, false, Decision::Approve),
        Ok(InReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, key, false, Decision::Approve),
        Ok(Approved)
    );
    assert!(!treasurer.can_post_ledger(
        false,
        doc.versions()[0].review.approved_by(treasurer.user_id)
    ));
    let (mut doc, key) = t.submitted(&Member {
        user_id: UserId::generate(),
        ..t.lead
    });
    assert_eq!(
        doc.decide(&mut t.book, &treasurer, key, false, Decision::Approve),
        Err(Error::Forbidden)
    );
}

#[test]
fn public_read_access_is_independent_of_review_eligibility() {
    let mut t = Team::new();
    let (mut doc, key) = t.submitted(&t.president);
    let saved = doc.clone();
    for who in [
        Member {
            department_id: Some(DepartmentId::generate()),
            ..t.lead
        },
        Member {
            department_id: None,
            ..t.lead
        },
        Member {
            role: Role::Auditor,
            ..t.vice
        },
        Member {
            role: Role::Admin,
            ..t.vice
        },
        Member {
            user_id: UserId::generate(),
            ..t.president
        },
        Member {
            archived: true,
            ..t.vice
        },
        Member {
            org_id: OrgId::generate(),
            ..t.vice
        },
        Member {
            term_id: TermId::generate(),
            ..t.lead
        },
    ] {
        assert_eq!(
            doc.pending_for(&t.book, &who, key, false),
            Err(Error::Forbidden)
        );
        assert_eq!(
            doc.decide(&mut t.book, &who, key, false, Decision::Approve),
            Err(Error::Forbidden)
        );
        assert_eq!(
            doc.decide(&mut t.book, &who, key, false, Decision::Reject(REASON)),
            Err(Error::Forbidden)
        );
    }
    for who in [t.vice, t.lead] {
        assert_eq!(
            doc.decide(&mut t.book, &who, key, true, Decision::Approve),
            Err(Error::Forbidden)
        );
        assert_eq!(
            doc.decide(&mut t.book, &who, key, true, Decision::Reject(REASON)),
            Err(Error::Forbidden)
        );
    }
    assert_eq!(doc, saved);
}

#[test]
fn rejection_requires_ten_unicode_characters_after_normalizing_whitespace() {
    let mut t = Team::new();
    let (mut doc, key) = t.submitted(&t.lead);
    let saved = doc.clone();
    for reason in [
        "",
        "  \n\t　 ",
        "가나다라마바사아자",
        "   가나다라   \t\n 마바사아  ",
    ] {
        assert_eq!(
            doc.decide(
                &mut t.book,
                &t.president,
                key,
                false,
                Decision::Reject(reason)
            ),
            Err(Error::ReasonTooShort)
        );
        assert_eq!(doc, saved);
    }
    let reason = "  대관\n 일정을   확인해요  ";
    assert_eq!("대관 일정을 확인해요".chars().count(), 11);
    assert_eq!(
        doc.decide(
            &mut t.book,
            &t.president,
            key,
            false,
            Decision::Reject(reason)
        ),
        Ok(Rejected)
    );
    let step = &doc.versions()[0].review.steps[0];
    assert_eq!(step.reason.as_deref(), Some("대관 일정을 확인해요"));
    assert_eq!(step.decision, ApprovalDecision::Rejected);
    assert_eq!(step.reviewer, Some(t.president.user_id));
    let (mut doc, key) = t.submitted(&t.lead);
    assert_eq!(
        doc.decide(
            &mut t.book,
            &t.vice,
            key,
            false,
            Decision::Reject("가나다라마바사아자차")
        ),
        Ok(Rejected)
    );
}

#[test]
fn a_single_rejection_closes_the_review_including_the_other_pending_position() {
    let mut t = Team::new();
    for (author, rejector, other) in [(t.lead, t.vice, t.president), (t.president, t.lead, t.vice)]
    {
        let (mut doc, key) = t.submitted(&author);
        assert_eq!(
            doc.decide(&mut t.book, &rejector, key, false, Decision::Reject(REASON)),
            Ok(Rejected)
        );
        let saved = doc.clone();
        for who in [other, rejector] {
            assert_eq!(
                doc.decide(&mut t.book, &who, key, false, Decision::Approve),
                Err(Error::WrongState)
            );
        }
        assert_eq!(doc, saved);
    }
}

#[test]
fn rejected_v1_survives_revision_and_neither_decision_carries_over_to_v2() {
    let mut t = Team::new();
    let (mut doc, v1) = t.submitted(&t.lead);
    doc.decide(&mut t.book, &t.president, v1, false, Decision::Approve)
        .unwrap();
    doc.decide(&mut t.book, &t.vice, v1, false, Decision::Reject(REASON))
        .unwrap();
    let original = doc.versions()[0].clone();
    assert_eq!(original.number, 1);
    assert_eq!(original.review.steps[1].reason.as_deref(), Some(REASON));
    assert_eq!(doc.edit(&t.lead, t.draft()), Err(Error::WrongState));
    assert_eq!(doc.revise(&t.vice, v1), Err(Error::Forbidden));
    doc.revise(&t.lead, v1).unwrap();
    assert_eq!(doc.status(), DocumentStatus::Draft);
    assert_eq!(doc.draft(), Some(&original.content));
    assert_eq!(
        doc.decide(&mut t.book, &t.president, v1, false, Decision::Approve),
        Err(Error::WrongState)
    );
    let mut revised = t.draft();
    revised.body = "오후 단체 경기".into();
    doc.edit(&t.lead, revised.clone()).unwrap();
    assert_eq!(
        doc.submit(&t.book, &t.lead, v1.version),
        Err(Error::VersionExists)
    );
    assert_eq!(doc.draft(), Some(&revised));
    let v2 = doc
        .submit(&t.book, &t.lead, DocumentVersionId::generate())
        .unwrap();
    assert_ne!(v1.version, v2.version);
    assert_eq!(doc.status(), InReview);
    assert_eq!(doc.versions()[1].number, 2);
    assert_eq!(doc.versions()[1].content, revised);
    assert!(
        doc.versions()[1]
            .review
            .steps
            .iter()
            .all(|s| s.decision == ApprovalDecision::Pending
                && s.reviewer.is_none()
                && s.reason.is_none())
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.president, v1, false, Decision::Approve),
        Err(Error::StaleReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, v2, false, Decision::Approve),
        Ok(InReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.president, v2, false, Decision::Approve),
        Ok(Approved)
    );
    assert_eq!(doc.versions()[0], original);
    assert_eq!(doc.versions()[0].review.status(), Rejected);
    assert_ne!(
        doc.versions()[0].content.files,
        doc.versions()[1].content.files
    );
}

#[test]
fn only_the_active_author_can_submit_a_complete_draft_in_scope() {
    let t = Team::new();
    for actor in [
        Member {
            role: Role::Admin,
            ..t.president
        },
        Member {
            role: Role::Auditor,
            ..t.president
        },
        Member {
            archived: true,
            ..t.lead
        },
    ] {
        assert_eq!(
            Document::new(DocumentId::generate(), &actor, t.draft()),
            Err(Error::Forbidden)
        );
    }
    let mut doc = Document::new(DocumentId::generate(), &t.lead, Draft::default()).unwrap();
    let id = DocumentVersionId::generate();
    for invalid in [
        Draft {
            title: "  ".into(),
            ..t.draft()
        },
        Draft {
            body: "\n".into(),
            ..t.draft()
        },
        Draft {
            department_id: None,
            ..t.draft()
        },
    ] {
        doc.edit(&t.lead, invalid).unwrap();
        assert_eq!(
            doc.submit(&t.book, &t.lead, id),
            Err(Error::IncompleteDraft)
        );
    }
    doc.edit(&t.lead, t.draft()).unwrap();
    let saved = doc.clone();
    for who in [
        t.vice,
        Member {
            term_id: TermId::generate(),
            ..t.lead
        },
        Member {
            org_id: OrgId::generate(),
            ..t.lead
        },
        Member {
            archived: true,
            ..t.lead
        },
        Member {
            department_id: Some(DepartmentId::generate()),
            ..t.lead
        },
    ] {
        assert_eq!(doc.submit(&t.book, &who, id), Err(Error::Forbidden));
    }
    assert_eq!(doc.edit(&t.vice, t.draft()), Err(Error::Forbidden));
    assert_eq!(doc, saved);
    doc.submit(&t.book, &t.lead, id).unwrap();
    assert_eq!(doc.versions().len(), 1);
}

#[test]
fn in_review_and_approved_versions_are_locked() {
    let mut t = Team::new();
    let (mut doc, key) = t.submitted(&t.lead);
    for actor in [None, Some(t.president), Some(t.vice)] {
        if let Some(who) = actor {
            doc.decide(&mut t.book, &who, key, false, Decision::Approve)
                .unwrap();
        }
        let saved = doc.clone();
        assert_eq!(doc.edit(&t.lead, t.draft()), Err(Error::WrongState));
        assert_eq!(
            doc.submit(&t.book, &t.lead, DocumentVersionId::generate()),
            Err(Error::WrongState)
        );
        assert_eq!(doc.revise(&t.lead, key), Err(Error::WrongState));
        assert_eq!(doc, saved);
    }
    let saved = doc.clone();
    assert_eq!(
        doc.decide(
            &mut t.book,
            &t.president,
            key,
            false,
            Decision::Reject(REASON)
        ),
        Err(Error::WrongState)
    );
    assert_eq!(doc, saved);
}

#[test]
fn correcting_the_department_keeps_the_original_but_restarts_review() {
    let mut t = Team::new();
    let (mut doc, v1) = t.submitted(&t.president);
    let next = DepartmentId::generate();
    let replacement = Member {
        user_id: UserId::generate(),
        department_id: Some(next),
        ..t.lead
    };
    for who in [t.president, t.lead, replacement] {
        assert_eq!(
            doc.correct_department(&mut t.book, &who, v1, false, next),
            Err(Error::Forbidden)
        );
    }
    assert_eq!(
        doc.correct_department(&mut t.book, &t.vice, v1, true, next),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.correct_department(&mut t.book, &t.vice, v1, false, t.department),
        Err(Error::UnchangedDepartment)
    );
    doc.decide(&mut t.book, &t.lead, v1, false, Decision::Approve)
        .unwrap();
    let before = doc.versions()[0].clone();
    let new = doc
        .correct_department(&mut t.book, &t.vice, v1, false, next)
        .unwrap();
    assert_ne!(new, v1);
    assert_eq!(new.version, v1.version);
    assert_eq!(doc.versions()[0].content, before.content);
    assert_eq!(doc.versions()[0].previous_reviews, [before.review]);
    assert_eq!(doc.versions()[0].review.corrected_by, Some(t.vice.user_id));
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, v1, false, Decision::Approve),
        Err(Error::StaleReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.lead, new, false, Decision::Approve),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.decide(&mut t.book, &t.vice, new, false, Decision::Approve),
        Ok(InReview)
    );
    assert_eq!(
        doc.decide(&mut t.book, &replacement, new, false, Decision::Approve),
        Ok(Approved)
    );
}

#[test]
fn a_rejected_correction_becomes_the_next_drafts_assignment_without_rewriting_v1() {
    let mut t = Team::new();
    let (mut doc, first) = t.submitted(&t.president);
    let next = DepartmentId::generate();
    let new_lead = Member {
        department_id: Some(next),
        user_id: UserId::generate(),
        ..t.lead
    };
    let corrected = doc
        .correct_department(&mut t.book, &t.vice, first, false, next)
        .unwrap();
    doc.decide(
        &mut t.book,
        &new_lead,
        corrected,
        false,
        Decision::Reject(REASON),
    )
    .unwrap();
    assert_eq!(doc.revise(&t.president, first), Err(Error::StaleReview));
    doc.revise(&t.president, corrected).unwrap();
    assert_eq!(doc.draft().unwrap().department_id, Some(next));
    let mut edit = doc.draft().unwrap().clone();
    edit.body.push_str(" · 대관 일정 확정");
    doc.edit(&t.president, edit).unwrap();
    let second = doc
        .submit(&t.book, &t.president, DocumentVersionId::generate())
        .unwrap();
    assert_eq!(
        doc.pending_for(&t.book, &t.lead, second, false),
        Err(Error::Forbidden)
    );
    assert_eq!(
        doc.pending_for(&t.book, &new_lead, second, false),
        Ok(ApproverKind::DeptLead)
    );
    let history = doc.versions();
    assert_eq!(history[0].content.department_id, Some(t.department));
    assert_eq!(history[0].review.status(), Rejected);
    assert_eq!(history[1].review.department_id, next);
    assert!(history[1].previous_reviews.is_empty());
}

#[test]
fn submission_uses_the_current_role_but_submitted_versions_keep_their_own_routing() {
    let mut t = Team::new();
    let (mut doc, first) = t.submitted(&t.lead);
    let promoted = Member {
        user_id: t.lead.user_id,
        ..t.president
    };
    doc.decide(&mut t.book, &t.vice, first, false, Decision::Reject(REASON))
        .unwrap();
    doc.revise(&promoted, first).unwrap();
    doc.edit(&promoted, t.draft()).unwrap();
    let second = doc
        .submit(&t.book, &promoted, DocumentVersionId::generate())
        .unwrap();
    let other_lead = Member {
        user_id: UserId::generate(),
        ..t.lead
    };
    assert_eq!(
        doc.pending_for(&t.book, &other_lead, second, false),
        Ok(ApproverKind::DeptLead)
    );
    assert_eq!(
        doc.pending_for(&t.book, &promoted, second, false),
        Err(Error::Forbidden)
    );
    assert_eq!(doc.versions()[0].author_role, Role::DeptLead);
    assert_eq!(doc.versions()[1].author_role, Role::President);
    assert_eq!(
        doc.versions()[0].review.steps[0].kind,
        ApproverKind::President
    );
}

#[test]
fn correction_is_not_a_way_to_retract_an_approval_or_change_an_ordinary_submission() {
    let mut t = Team::new();
    let next = DepartmentId::generate();
    let (mut doc, key) = t.submitted(&t.lead);
    assert_eq!(
        doc.correct_department(&mut t.book, &t.president, key, false, next),
        Err(Error::Forbidden)
    );
    let (mut doc, key) = t.submitted(&t.vice);
    doc.decide(&mut t.book, &t.president, key, false, Decision::Approve)
        .unwrap();
    assert_eq!(
        doc.correct_department(&mut t.book, &t.president, key, false, next),
        Err(Error::AlreadyDecided)
    );
    doc.decide(&mut t.book, &t.lead, key, false, Decision::Reject(REASON))
        .unwrap();
    assert_eq!(
        doc.correct_department(&mut t.book, &t.president, key, false, next),
        Err(Error::WrongState)
    );
}

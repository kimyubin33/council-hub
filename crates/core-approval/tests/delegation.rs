//! PLAN 2.4 and rules 22–23. All times are server-provided UTC seconds.
#![allow(clippy::unwrap_used)]

use core_approval::{
    ApprovalError as E, Decision, DelegationEventKind as Event, DelegationStatus as State,
    Delegations, Document, Draft, EndReason, Matter, ReviewTarget, WaitStatus,
};
use core_types::{
    ApproverKind, DelegationId, DepartmentId, DocumentId, DocumentStatus, DocumentVersionId,
    Member, OrgId, Role, TermId, UserId,
};

const DAY: u64 = 86_400;

struct Council {
    members: Vec<Member>,
    book: Delegations,
    id: DelegationId,
}

impl Council {
    fn new() -> Self {
        let org_id = OrgId::generate();
        let term_id = TermId::generate();
        let member = |role, department_id| Member {
            org_id,
            term_id,
            user_id: UserId::generate(),
            role,
            department_id,
            archived: false,
        };
        let mut members = vec![
            member(Role::President, None),
            member(Role::VicePresident, None),
        ];
        for role in [
            Role::Treasurer,
            Role::DeptLead,
            Role::DeptLead,
            Role::DeptLead,
        ] {
            let department = Some(DepartmentId::generate());
            members.push(member(role, department));
            members.push(member(role, department));
        }
        let mut book = Delegations::new(org_id, term_id, 0);
        book.replace_roster(&members).unwrap();
        Self {
            members,
            book,
            id: DelegationId::generate(),
        }
    }
    fn draft_for(&self, author: usize, department: usize, matter: Matter) -> Document {
        Document::for_matter(
            DocumentId::generate(),
            &self.members[author],
            matter,
            Draft {
                title: "체육대회".into(),
                body: "행사 일정 검토".into(),
                department_id: self.members[department].department_id,
                ..Draft::default()
            },
        )
        .unwrap()
    }
    fn submit(&self, author: usize, department: usize) -> (Document, ReviewTarget) {
        let mut doc = self.draft_for(author, department, Matter::Ordinary);
        let key = doc
            .submit(
                &self.book,
                &self.members[author],
                DocumentVersionId::generate(),
            )
            .unwrap();
        (doc, key)
    }
    fn schedule(&mut self, start: u64, end: u64) {
        self.book
            .schedule(self.id, &self.members[0], &self.members[2], start, end)
            .unwrap();
    }
    fn propose(&mut self, doc: &Document) -> Result<(), E> {
        let m = &self.members;
        self.book
            .propose(self.id, &m[1], &m[0], &m[2], doc, 14 * DAY)
    }
    fn state(&self) -> State {
        self.book.get(self.id).unwrap().status
    }
}

#[test]
fn an_old_session_cannot_bypass_the_mandate_or_use_a_revoked_role() {
    let mut c = Council::new();
    let (mut doc, key) = c.submit(4, 4);
    c.schedule(0, DAY);
    let m = &c.members;
    let fake = Member {
        user_id: m[2].user_id,
        ..m[0]
    };
    assert_eq!(
        doc.decide(&mut c.book, &fake, key, false, Decision::Approve),
        Err(E::Forbidden)
    );
    let remaining: Vec<_> = m
        .iter()
        .copied()
        .filter(|a| a.user_id != m[1].user_id)
        .collect();
    c.book.replace_roster(&remaining).unwrap();
    assert_eq!(
        doc.decide(&mut c.book, &m[1], key, false, Decision::Approve),
        Err(E::Forbidden)
    );
    c.book.replace_roster(&[]).unwrap();
    assert_eq!(
        doc.decide(&mut c.book, &m[0], key, false, Decision::Approve),
        Err(E::Forbidden)
    );
    assert_eq!(doc.status(), DocumentStatus::InReview);
}

#[test]
fn changing_an_auditor_does_not_cancel_eligible_voters_consents() {
    let mut c = Council::new();
    let (doc, _) = c.submit(4, 4);
    c.book.advance_to(7 * DAY).unwrap();
    c.propose(&doc).unwrap();
    c.book.consent(c.id, &c.members[1], &doc).unwrap();
    let auditor = Member {
        role: Role::Auditor,
        user_id: UserId::generate(),
        ..c.members[0]
    };
    let mut roster = c.members.clone();
    roster.push(auditor);
    c.book.replace_roster(&roster).unwrap();
    assert_eq!(c.state(), State::Collecting);
    assert_eq!(c.book.consent(c.id, &auditor, &doc), Err(E::Forbidden));
    assert_eq!(c.book.get(c.id).unwrap().consents.len(), 1);
}

#[test]
fn ratified_deadlines_are_measured_from_the_current_round() {
    let mut c = Council::new();
    let officer = c.members[0];
    let empty = || Delegations::new(officer.org_id, officer.term_id, 0);
    assert!(empty().with_delays(0, DAY).is_err());
    assert!(empty().with_delays(DAY, DAY).is_err());
    c.book = c.book.with_delays(2 * DAY, 5 * DAY).unwrap();
    let (doc, _) = c.submit(4, 4);
    c.book.advance_to(2 * DAY).unwrap();
    assert_eq!(
        c.book.wait_status(&doc, &officer),
        Ok(WaitStatus::ReminderDue)
    );
    assert_eq!(c.propose(&doc), Err(E::TooEarly));
    c.book.advance_to(5 * DAY).unwrap();
    c.propose(&doc).unwrap();
    assert_eq!(c.state(), State::Collecting);
}

#[test]
fn advance_notice_starts_at_the_boundary_and_expires_once_at_the_end() {
    let mut c = Council::new();
    let (mut doc, key) = c.submit(4, 4);
    c.schedule(50, 100);
    let m = &c.members;
    assert_eq!(c.state(), State::Scheduled);
    c.book.advance_to(49).unwrap();
    c.book.on_login(&m[0]).unwrap();
    assert_eq!(
        doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
        Err(E::InactiveDelegation)
    );
    assert!(c.book.can_post_ledger(&m[2], false));
    c.book.advance_to(50).unwrap();
    assert_eq!(c.state(), State::Active);
    assert!(!c.book.can_post_ledger(&m[2], false));
    assert!(c.book.can_post_ledger(&m[3], false));
    assert_eq!(
        doc.decide(&mut c.book, &m[0], key, false, Decision::Approve),
        Err(E::Forbidden)
    );
    c.book.advance_to(99).unwrap();
    assert_eq!(c.state(), State::Active);
    assert_eq!(c.book.advance_to(98), Err(E::ClockReversed));
    c.book.advance_to(100).unwrap();
    assert_eq!(c.state(), State::Ended(EndReason::Expired));
    assert!(c.book.can_post_ledger(&m[2], false));
    assert_eq!(
        doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
        Err(E::InactiveDelegation)
    );
    c.book.advance_to(101).unwrap();
    let events = c.book.drain_events();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].at, events[0].kind), (50, Event::Started));
    assert_eq!(
        (events[1].at, events[1].kind),
        (100, Event::Ended(EndReason::Expired))
    );
    assert!(c.book.drain_events().is_empty());
}

#[test]
fn advance_designation_needs_a_current_officer_and_one_treasurer_in_the_same_term() {
    let mut c = Council::new();
    let m = &c.members;
    for candidate in [
        m[4],
        m[0],
        Member {
            term_id: TermId::generate(),
            ..m[2]
        },
        Member {
            archived: true,
            ..m[2]
        },
        Member {
            org_id: OrgId::generate(),
            ..m[2]
        },
        Member {
            user_id: m[4].user_id,
            ..m[2]
        },
    ] {
        assert_eq!(
            c.book.schedule(c.id, &m[0], &candidate, 0, 5),
            Err(E::Forbidden)
        );
    }
    assert_eq!(c.book.schedule(c.id, &m[4], &m[2], 0, 5), Err(E::Forbidden));
    c.book.advance_to(2).unwrap();
    for (start, end) in [(1, 4), (3, 3), (4, 3)] {
        assert_eq!(
            c.book.schedule(c.id, &m[0], &m[2], start, end),
            Err(E::InvalidPeriod)
        );
    }
    c.book.schedule(c.id, &m[0], &m[2], 2, 8).unwrap();
    assert_eq!(
        c.book.schedule(c.id, &m[0], &m[2], 9, 10),
        Err(E::DuplicateDelegation)
    );
    for officer in [0, 1] {
        assert_eq!(
            c.book
                .schedule(DelegationId::generate(), &m[officer], &m[3], 7, 10),
            Err(E::OverlappingDelegation)
        );
    }
    c.book
        .schedule(DelegationId::generate(), &m[1], &m[3], 8, 10)
        .unwrap();
    c.book.advance_to(11).unwrap();
    let events = c.book.drain_events();
    assert_eq!(
        events.iter().map(|e| e.at).collect::<Vec<_>>(),
        [2, 8, 8, 10]
    );
}

#[test]
fn reminder_at_three_days_and_consent_only_after_seven_full_days_of_silence() {
    let mut c = Council::new();
    c.book.advance_to(123).unwrap();
    let (mut doc, key) = c.submit(4, 4);
    for (elapsed, status) in [
        (3 * DAY - 1, WaitStatus::Waiting),
        (3 * DAY, WaitStatus::ReminderDue),
        (7 * DAY - 1, WaitStatus::ReminderDue),
    ] {
        c.book.advance_to(123 + elapsed).unwrap();
        assert_eq!(c.book.wait_status(&doc, &c.members[0]), Ok(status));
        assert_eq!(c.propose(&doc), Err(E::TooEarly));
    }
    c.book.advance_to(123 + 7 * DAY).unwrap();
    assert_eq!(
        c.book.wait_status(&doc, &c.members[0]),
        Ok(WaitStatus::ConsentAvailable)
    );
    doc.decide(&mut c.book, &c.members[0], key, false, Decision::Approve)
        .unwrap();
    assert!(c.propose(&doc).is_err());
    assert!(c.book.get(c.id).is_none());
}

#[test]
fn strict_majority_and_the_other_officer_are_both_required_and_votes_are_distinct() {
    for officer_first in [false, true] {
        let mut c = Council::new();
        let (mut doc, key) = c.submit(4, 4);
        c.book.advance_to(7 * DAY).unwrap();
        c.propose(&doc).unwrap();
        let m = &c.members;
        assert_eq!(c.state(), State::Collecting);
        assert_eq!(c.book.get(c.id).unwrap().required_leads, 5);
        assert!(c.book.drain_events().is_empty());
        for voter in [
            m[0],
            m[2],
            Member {
                user_id: UserId::generate(),
                ..m[3]
            },
            Member {
                archived: true,
                ..m[6]
            },
            Member {
                term_id: TermId::generate(),
                ..m[4]
            },
        ] {
            assert_eq!(c.book.consent(c.id, &voter, &doc), Err(E::Forbidden));
        }
        if officer_first {
            c.book.consent(c.id, &m[1], &doc).unwrap();
        }
        for who in &m[3..7] {
            c.book.consent(c.id, who, &doc).unwrap();
        }
        assert_eq!(c.book.consent(c.id, &m[3], &doc), Err(E::DuplicateConsent));
        assert_eq!(c.state(), State::Collecting);
        assert_eq!(
            doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
            Err(E::InactiveDelegation)
        );
        if !officer_first {
            c.book.consent(c.id, &m[7], &doc).unwrap();
        }
        assert_eq!(c.state(), State::Collecting);
        c.book.advance_to(8 * DAY).unwrap();
        c.book
            .consent(c.id, &m[if officer_first { 7 } else { 1 }], &doc)
            .unwrap();
        assert_eq!(c.state(), State::Active);
        let events = c.book.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].at, 8 * DAY);
        assert_eq!(events[0].id, c.id);
        assert_eq!(
            doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
            Ok(DocumentStatus::InReview)
        );
        assert_eq!(
            doc.decide(&mut c.book, &m[1], key, false, Decision::Approve),
            Ok(DocumentStatus::Approved)
        );
        let step = &doc.versions()[0].review.steps[0];
        assert_eq!(step.kind, ApproverKind::President);
        assert_eq!(step.decided_as(), ApproverKind::Delegate);
        assert_eq!(step.reviewer, Some(m[2].user_id));
        let stamp = step.delegation.unwrap();
        assert_eq!(stamp.id, c.id);
        assert_eq!(stamp.absent, m[0].user_id);
        c.book.on_login(&m[0]).unwrap();
        assert_eq!(c.state(), State::Ended(EndReason::Returned));
        assert!(
            !c.book
                .can_post_ledger(&m[2], doc.versions()[0].review.approved_by(m[2].user_id))
        );
    }
}

#[test]
fn consent_is_tied_to_the_pending_request_and_ends_after_a_reply_or_replacement() {
    let mut c = Council::new();
    let (mut doc, key) = c.submit(4, 4);
    let (other, _) = c.submit(4, 4);
    c.book.advance_to(7 * DAY).unwrap();
    c.propose(&doc).unwrap();
    let m = &c.members;
    assert_eq!(c.book.consent(c.id, &m[1], &other), Err(E::StaleReview));
    c.book.consent(c.id, &m[1], &doc).unwrap();
    doc.decide(
        &mut c.book,
        &m[0],
        key,
        false,
        Decision::Reject("행사 일정을 보완해 주세요."),
    )
    .unwrap();
    assert_eq!(c.state(), State::Ended(EndReason::RequestClosed));
    assert!(c.book.consent(c.id, &m[4], &doc).is_err());
    doc.revise(&m[4], key).unwrap();
    doc.submit(&c.book, &m[4], DocumentVersionId::generate())
        .unwrap();
    assert_eq!(c.book.wait_status(&doc, &m[0]), Ok(WaitStatus::Waiting));
}

#[test]
fn login_cancels_pending_or_active_authority_and_does_not_reopen_a_signed_position() {
    let mut c = Council::new();
    let (mut doc, key) = c.submit(4, 4);
    c.book.advance_to(7 * DAY).unwrap();
    c.propose(&doc).unwrap();
    let m = &c.members;
    c.book.on_login(&m[0]).unwrap();
    assert_eq!(c.state(), State::Ended(EndReason::Returned));
    assert!(c.book.drain_events().is_empty());
    let id = DelegationId::generate();
    c.book
        .schedule(id, &m[0], &m[3], 7 * DAY, 10 * DAY)
        .unwrap();
    c.book.on_login(&m[1]).unwrap();
    assert_eq!(c.book.get(id).unwrap().status, State::Active);
    doc.decide_as_delegate(&c.book, id, &m[3], key, false, Decision::Approve)
        .unwrap();
    c.book.advance_to(8 * DAY).unwrap();
    c.book.on_login(&m[0]).unwrap();
    assert_eq!(
        doc.decide(&mut c.book, &m[0], key, false, Decision::Approve),
        Err(E::AlreadyDecided)
    );
    let (mut other, target) = c.submit(6, 6);
    assert_eq!(
        other.decide_as_delegate(&c.book, id, &m[3], target, false, Decision::Approve),
        Err(E::InactiveDelegation)
    );
    assert_eq!(
        other.decide(&mut c.book, &m[0], target, false, Decision::Approve),
        Ok(DocumentStatus::InReview)
    );
    assert!(c.book.can_post_ledger(&m[3], false));
    assert_eq!(
        c.book.drain_events()[1].kind,
        Event::Ended(EndReason::Returned)
    );
}

#[test]
fn no_self_review_conflicts_unassigned_delegates_or_foreign_documents() {
    let mut c = Council::new();
    c.schedule(0, DAY);
    let m = &c.members;
    let (mut own, key) = c.submit(2, 2);
    let before = own.clone();
    for action in [
        Decision::Approve,
        Decision::Reject("수정 후 다시 제출해 주세요."),
    ] {
        assert_eq!(
            own.decide_as_delegate(&c.book, c.id, &m[2], key, false, action),
            Err(E::Forbidden)
        );
    }
    assert_eq!(own, before);
    let (mut doc, key) = c.submit(4, 4);
    let before = doc.clone();
    for invalid in [
        m[3],
        m[1],
        m[4],
        Member {
            archived: true,
            ..m[2]
        },
        Member {
            role: Role::DeptLead,
            ..m[2]
        },
    ] {
        assert_eq!(
            doc.decide_as_delegate(&c.book, c.id, &invalid, key, false, Decision::Approve),
            Err(E::Forbidden)
        );
    }
    assert_eq!(
        doc.decide_as_delegate(&c.book, c.id, &m[2], key, true, Decision::Approve),
        Err(E::Forbidden)
    );
    assert_eq!(
        doc.decide_as_delegate(
            &c.book,
            DelegationId::generate(),
            &m[2],
            key,
            false,
            Decision::Approve
        ),
        Err(E::InactiveDelegation)
    );
    assert_eq!(
        doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Reject("짧음")),
        Err(E::ReasonTooShort)
    );
    assert_eq!(doc, before);
    let foreign = Council::new();
    let (mut other, key) = foreign.submit(4, 4);
    assert_eq!(
        other.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
        Err(E::Forbidden)
    );
}

#[test]
fn treasurer_cannot_fill_two_positions_even_if_their_department_is_assigned() {
    let mut c = Council::new();
    c.schedule(0, DAY);
    let m = &c.members;
    for delegate_first in [true, false] {
        let (mut doc, key) = c.submit(1, 2);
        if delegate_first {
            doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve)
                .unwrap();
            assert_eq!(
                doc.decide(&mut c.book, &m[2], key, false, Decision::Approve),
                Err(E::AlreadyDecided)
            );
            assert_eq!(
                doc.decide(&mut c.book, &m[3], key, false, Decision::Approve),
                Ok(DocumentStatus::Approved)
            );
        } else {
            doc.decide(&mut c.book, &m[2], key, false, Decision::Approve)
                .unwrap();
            assert_eq!(
                doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
                Err(E::AlreadyDecided)
            );
            assert_eq!(doc.status(), DocumentStatus::InReview);
        }
    }
}

#[test]
fn vice_president_delegation_rejects_as_the_vice_president_and_keeps_the_reason() {
    let mut c = Council::new();
    let m = &c.members;
    let (mut doc, key) = c.submit(4, 4);
    c.book.schedule(c.id, &m[1], &m[2], 0, 500).unwrap();
    let reason = "예산 근거를 보완해 주세요.";
    assert_eq!(
        doc.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Reject(reason)),
        Ok(DocumentStatus::Rejected)
    );
    let step = &doc.versions()[0].review.steps[1];
    assert_eq!(step.kind, ApproverKind::VicePresident);
    assert_eq!(step.reason.as_deref(), Some(reason));
    assert_eq!(step.delegation.unwrap().absent, m[1].user_id);
}

#[test]
fn protected_actions_are_frozen_for_everyone_including_the_other_officer() {
    for kind in [
        Matter::RoleChange,
        Matter::ApprovalRuleChange,
        Matter::RegulationAmendment,
    ] {
        let mut c = Council::new();
        let mut underway = c.draft_for(4, 4, kind);
        let mut new = c.draft_for(4, 4, kind);
        let key = underway
            .submit(&c.book, &c.members[4], DocumentVersionId::generate())
            .unwrap();
        c.schedule(0, DAY);
        let m = &c.members;
        assert_eq!(c.book.require_allowed(kind), Err(E::Suspended));
        assert_eq!(
            new.submit(&c.book, &m[4], DocumentVersionId::generate()),
            Err(E::Suspended)
        );
        assert_eq!(
            underway.decide(&mut c.book, &m[1], key, false, Decision::Approve),
            Err(E::Suspended)
        );
        assert_eq!(
            underway.decide_as_delegate(&c.book, c.id, &m[2], key, false, Decision::Approve),
            Err(E::Suspended)
        );
        c.book.advance_to(DAY).unwrap();
        assert_eq!(
            underway.decide(&mut c.book, &m[1], key, false, Decision::Approve),
            Ok(DocumentStatus::InReview)
        );
    }
}

#[test]
fn revocation_and_changes_in_the_electorate_invalidate_outdated_authority() {
    let mut c = Council::new();
    let (doc, _) = c.submit(4, 4);
    c.book.advance_to(7 * DAY).unwrap();
    c.propose(&doc).unwrap();
    let mut roster = c.members.clone();
    roster.push(roster[4]);
    assert_eq!(c.book.replace_roster(&roster), Err(E::InvalidRoster));
    assert_eq!(c.state(), State::Collecting);
    roster.truncate(9);
    c.book.replace_roster(&roster).unwrap();
    assert_eq!(c.state(), State::Ended(EndReason::MembershipChanged));
    c.id = DelegationId::generate();
    c.propose(&doc).unwrap();
    assert_eq!(c.book.get(c.id).unwrap().required_leads, 4);
    c.book.advance_to(14 * DAY).unwrap();
    assert_eq!(c.state(), State::Ended(EndReason::Expired));
    let id = DelegationId::generate();
    c.book
        .schedule(id, &roster[0], &roster[2], 14 * DAY, 18 * DAY)
        .unwrap();
    roster.remove(2);
    c.book.replace_roster(&roster).unwrap();
    assert_eq!(
        c.book.get(id).unwrap().status,
        State::Ended(EndReason::MembershipChanged)
    );
}

#[test]
fn a_department_correction_restarts_the_wait_for_the_new_review_round() {
    let mut c = Council::new();
    let (mut doc, key) = c.submit(0, 4);
    c.book.advance_to(7 * DAY).unwrap();
    let m = &c.members;
    assert_eq!(
        c.book.wait_status(&doc, &m[1]),
        Ok(WaitStatus::ConsentAvailable)
    );
    doc.correct_department(&mut c.book, &m[1], key, false, m[6].department_id.unwrap())
        .unwrap();
    assert_eq!(c.book.wait_status(&doc, &m[1]), Ok(WaitStatus::Waiting));
}

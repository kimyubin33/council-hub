use core_types::{DepartmentId, Member, OrgId, Role, RoomAccess::*, RoomKind::*, TermId, UserId};

fn member(role: Role) -> Member {
    Member {
        org_id: OrgId::generate(),
        term_id: TermId::generate(),
        user_id: UserId::generate(),
        role,
        department_id: matches!(role, Role::DeptLead | Role::Treasurer)
            .then(DepartmentId::generate),
        archived: false,
    }
}

#[test]
fn six_roles_have_separate_room_and_record_grants() {
    let foreign = Some(DepartmentId::generate());
    // Plaza, officers, finance, own department, other department, joined project, other project.
    for (role, grants, records) in [
        (
            Role::President,
            [Write, Write, Read, Write, Write, Write, Write],
            true,
        ),
        (
            Role::VicePresident,
            [Write, Write, Read, Write, Write, Write, Write],
            true,
        ),
        (
            Role::Treasurer,
            [Write, Write, Write, Write, Denied, Write, Denied],
            true,
        ),
        (
            Role::DeptLead,
            [Write, Denied, Denied, Write, Denied, Write, Denied],
            true,
        ),
        (
            Role::Auditor,
            [Read, Read, Read, Read, Read, Read, Read],
            true,
        ),
        (Role::Admin, [Denied; 7], false),
    ] {
        let mut who = member(role);
        let rooms = [
            (Plaza, None, false),
            (Executive, None, false),
            (Finance, None, false),
            (Department, who.department_id.or(foreign), false),
            (Department, foreign, false),
            (Project, None, true),
            (Project, None, false),
        ];
        assert_eq!(who.can_read_records(), records);
        assert_eq!(who.can_manage_accounts(), role == Role::Admin);
        assert_eq!(who.can_read_audit(), role == Role::Auditor);
        for ((kind, dept, joined), expected) in rooms.into_iter().zip(grants) {
            assert_eq!(
                who.room_access(kind, dept, joined),
                expected,
                "{role:?} {kind:?}"
            );
        }
        who.archived = true;
        assert!(!who.can_manage_accounts());
        assert_eq!(who.can_read_records(), records);
        for ((kind, dept, joined), expected) in rooms.into_iter().zip(grants) {
            let archived = if expected == Write { Read } else { expected };
            assert_eq!(
                who.room_access(kind, dept, joined),
                archived,
                "archived {role:?} {kind:?}"
            );
        }
    }
}

#[test]
fn room_membership_does_not_replace_a_department_or_confer_financial_authority() {
    let mut lead = member(Role::DeptLead);
    assert_eq!(
        lead.room_access(Department, Some(DepartmentId::generate()), true),
        Denied
    );
    assert_eq!(lead.room_access(Executive, None, true), Denied);
    lead.department_id = None;
    assert_eq!(lead.room_access(Department, None, false), Denied);
    for role in [
        Role::President,
        Role::VicePresident,
        Role::DeptLead,
        Role::Admin,
        Role::Auditor,
        Role::Treasurer,
    ] {
        let mut who = member(role);
        assert_eq!(who.can_post_ledger(false, false), role == Role::Treasurer);
        assert!(!who.can_post_ledger(true, false));
        assert!(!who.can_post_ledger(false, true));
        who.archived = true;
        assert!(!who.can_post_ledger(false, false));
    }
}

#[test]
fn review_requires_an_independent_reviewer_and_the_assigned_department() {
    let mut lead = member(Role::DeptLead);
    let chair = member(Role::President);
    let vice = member(Role::VicePresident);
    let dept = lead.department_id;
    assert!(chair.can_review(lead.user_id, lead.role, dept, false));
    assert!(vice.can_review(chair.user_id, chair.role, dept, false));
    assert!(lead.can_review(chair.user_id, chair.role, dept, false));
    assert!(!lead.can_review(
        chair.user_id,
        chair.role,
        Some(DepartmentId::generate()),
        false
    ));
    assert!(!lead.can_review(chair.user_id, Role::DeptLead, dept, false));
    assert!(!chair.can_review(chair.user_id, chair.role, dept, false));
    assert!(!vice.can_review(lead.user_id, lead.role, dept, true));
    for role in [Role::Admin, Role::Auditor] {
        assert!(!member(role).can_review(lead.user_id, lead.role, dept, false));
    }
    lead.archived = true;
    assert!(!lead.can_review(chair.user_id, chair.role, dept, false));
}

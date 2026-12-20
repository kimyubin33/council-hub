use crate::{
    live::Live,
    view::{Account, MENU, View, entry},
};
use core_types::{
    DepartmentId, Member, OrgId, RecordId, RecordKind, Role, RoomAccess, RoomId, RoomKind, TermId,
    UserId,
    workspace::{Profile, Read, Record, Response, Room, RoomAction, Term, Workspace},
};
use scraper::{Html, Selector};
use std::collections::HashSet;

pub fn fixture(role: Role, archived: bool) -> Account {
    let dept = DepartmentId::generate();
    let member = Member {
        org_id: OrgId::generate(),
        user_id: UserId::generate(),
        term_id: TermId::generate(),
        archived,
        role,
        department_id: matches!(role, Role::DeptLead | Role::Treasurer).then_some(dept),
    };
    let mut menus = vec!["settings".into()];
    if member.can_read_records() {
        menus.extend(["rooms".into(), "records".into()]);
    }
    if member.can_manage_accounts() {
        menus.push("accounts".into());
    }
    if !archived
        && matches!(
            role,
            Role::President | Role::VicePresident | Role::DeptLead | Role::Treasurer
        )
    {
        menus.push("reviews".into());
    }
    if role != Role::Admin {
        menus.extend(["finance".into(), "rules".into()]);
    }
    let rooms = [
        ("전체 광장", RoomKind::Plaza, None),
        ("임원실", RoomKind::Executive, None),
        ("회계실", RoomKind::Finance, None),
        ("기획부", RoomKind::Department, Some(dept)),
        (
            "홍보부",
            RoomKind::Department,
            Some(DepartmentId::generate()),
        ),
        ("<img id=\"account\">", RoomKind::Project, None),
    ]
    .into_iter()
    .filter_map(|(name, kind, department_id)| {
        let access = member.room_access(kind, department_id, false);
        if access == RoomAccess::Denied {
            return None;
        }
        let mut actions = vec![RoomAction::ReadMessages, RoomAction::ReadFiles];
        if access == RoomAccess::Write {
            actions.push(RoomAction::WriteMessages);
        }
        Some(Room {
            id: RoomId::generate(),
            name: name.into(),
            kind,
            access,
            department_id,
            actions,
        })
    })
    .collect();
    let space = Workspace {
        terms: vec![
            Term {
                term_id: member.term_id,
                name: "<img onerror=invalid>".into(),
                role,
                archived,
            },
            Term {
                term_id: TermId::generate(),
                name: "다른 임기".into(),
                role: Role::Auditor,
                archived: true,
            },
        ],
        profile: Profile {
            member,
            late_receipts: 0,
            menus,
            read_only: archived || role == Role::Auditor,
        },
        rooms,
    };
    assert!(space.consistent());
    Account::Server(Box::new(Live::new(space)))
}

// Parse the same static shell and the simultaneously visible dynamic fragments.
// Repeated IDs on mutually exclusive pages are valid.
fn unique(view: &View) {
    let base = include_str!("../../ui/app/index.html");
    let Some((before, after)) = base.split_once("</body>") else {
        panic!("missing application shell body")
    };
    let screen = format!(
        "{}{}{}{}",
        view.nav(),
        view.side(),
        view.main(),
        view.panel_html()
    );
    let mut popups = vec![view.account_body(), view.search_body()];
    if view.account.demo() {
        popups.push(entry(0, "hit") + &entry(1, "hit"));
    }
    for popup in popups {
        let doc = Html::parse_document(&format!("{before}{screen}{popup}</body>{after}"));
        let Ok(selector) = Selector::parse("[id], button, input") else {
            panic!("invalid test selector")
        };
        let mut ids = HashSet::new();
        for element in doc.select(&selector) {
            let id = element.value().id().unwrap_or_default();
            assert!(!id.is_empty(), "missing ID: {}", element.html());
            assert!(
                ids.insert(id),
                "duplicate ID {id}, page {} sub {} tab {}",
                view.page,
                view.sub,
                view.tab
            );
        }
    }
}

#[test]
fn demo_controls_have_unique_ids_across_tabs_panels_and_dialogs() {
    let mut v = View::new(Account::preview(), true);
    for page in 0..MENU.len() {
        v.navigate(page);
        for i in 0..v.list().len().max(1) {
            v.sub = i;
            for t in 0..v.tabs().len().max(1) {
                v.tab = t;
                unique(&v);
            }
        }
    }
    v.select(0, false);
    unique(&v);
    v.select(0, true);
    unique(&v);
}

#[test]
fn live_controls_and_room_scopes_match_each_role_and_term() {
    for role in [
        Role::Admin,
        Role::President,
        Role::VicePresident,
        Role::Auditor,
        Role::Treasurer,
        Role::DeptLead,
    ] {
        for archived in [false, true] {
            if role == Role::Admin && archived {
                continue;
            }
            let mut v = View::new(fixture(role, archived), true);
            for page in 0..MENU.len() {
                if v.account.allows(page) {
                    v.navigate(page);
                    unique(&v);
                }
            }
            v.navigate(2);
            let html = v.side();
            if role == Role::DeptLead {
                assert!(
                    html.contains("기획부")
                        && !html.contains("홍보부")
                        && !v.matches("").contains("홍보부")
                );
            }
            if archived || role == Role::Auditor {
                assert!(!html.contains("작성 권한 있음"));
            }
            if matches!(role, Role::President | Role::VicePresident | Role::Auditor) {
                assert!(html.contains("&lt;img") && !html.contains("<img"));
            }
            if role != Role::Admin {
                v.tab = 1;
                let Account::Server(a) = &mut v.account else {
                    unreachable!()
                };
                let Some(request) = a.request(2, 0, 1) else {
                    unreachable!()
                };
                a.start(request);
                a.finish(Err("다시 시도".into()));
                unique(&v);
            }
        }
    }
}

#[test]
fn other_departments_records_do_not_create_room_links() {
    let mut v = View::new(fixture(Role::DeptLead, false), true);
    v.navigate(7);
    let id = RecordId::generate();
    let record = |body| Record {
        id,
        title: "타 부서 <em>서류".into(),
        status: "InReview".into(),
        kind: RecordKind::Document,
        version: 1,
        department: Some("홍보부".into()),
        body,
        room_id: None,
        actions: vec!["read".into()],
    };
    let Account::Server(a) = &mut v.account else {
        unreachable!()
    };
    let Some(request) = a.request(7, 0, 0) else {
        unreachable!()
    };
    a.start(request);
    a.finish(Ok(Response::Records {
        records: vec![record(None)],
        next_cursor: Some(id),
    }));
    a.start(Read::Record { id });
    a.finish(Ok(Response::Record(record(Some(
        "<script>예시</script>".into(),
    )))));
    unique(&v);
    assert!(v.main().contains("&lt;em&gt;") && v.panel_html().contains("&lt;script&gt;"));
    assert!(!v.panel_html().contains("방 열기"));
    v.navigate(2);
    assert!(!v.panel_html().contains("타 부서"));
}

#[test]
fn open_room_needs_both_a_record_action_and_a_visible_room() {
    let mut v = View::new(fixture(Role::DeptLead, false), true);
    v.navigate(7);
    let id = RecordId::generate();
    let Some(live) = v.account.live() else {
        unreachable!()
    };
    let room = live.space.rooms[1].id;
    for (room_id, open, visible) in [
        (room, true, true),
        (room, false, false),
        (RoomId::generate(), true, false),
    ] {
        let Account::Server(a) = &mut v.account else {
            unreachable!()
        };
        a.start(Read::Record { id });
        a.finish(Ok(Response::Record(Record {
            id,
            title: "부서 회의록".into(),
            kind: RecordKind::Minutes,
            version: 1,
            department: None,
            status: "Confirmed".into(),
            body: Some("공개 기록".into()),
            room_id: Some(room_id),
            actions: if open {
                vec!["open_room".into()]
            } else {
                vec!["read".into()]
            },
        })));
        unique(&v);
        assert_eq!(v.panel_html().contains("방 열기"), visible);
    }
}

#[test]
fn contradictory_grants_and_mismatched_ids_are_rejected() {
    let Account::Server(mut a) = fixture(Role::DeptLead, false) else {
        unreachable!()
    };
    a.space.rooms.push(a.space.rooms[0].clone());
    assert!(!a.space.consistent());
    a.space.rooms.pop();
    a.space.rooms[0].access = RoomAccess::Read;
    assert!(!a.space.consistent());
    let Some(request) = a.request(2, 0, 1) else {
        unreachable!()
    };
    a.start(request);
    a.finish(Ok(Response::Files {
        files: vec![core_types::workspace::FileInfo {
            name: "다른 방".into(),
            id: core_types::FileId::generate(),
            room_id: RoomId::generate(),
        }],
    }));
    assert!(a.data.is_none());
    a.reset();
    a.finish(Ok(Response::Messages { messages: vec![] }));
    assert!(a.data.is_none());
}

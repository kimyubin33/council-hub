use super::*;
use crate::{tests::fixture, view::Account};
use core_approval::{Delegations, Document};
use core_types::{DocumentVersionId, Member};
use serde_json::json;

#[test]
fn preview_never_runs_html_or_embeds_external_content() {
    let html = render::markdown(
        "## 행사\n\n**안내**\n\n<script>bad()</script>\n\n[클릭](javascript:bad) ![이미지](https://example.test/photo) <img onerror=bad>",
    );
    assert!(html.contains("<h2>행사") && html.contains("<strong>안내"));
    for s in ["<script", "<img", "href=", "javascript:", "src="] {
        assert!(!html.contains(s));
    }
}

#[test]
fn device_draft_cannot_be_submitted_with_a_stale_precheck() {
    let mut e = Editor {
        kind: "plan".into(),
        id: Some(DocumentId::generate()),
        local: Some("device".into()),
        checked: true,
        draft: Draft {
            title: "회의".into(),
            body: "행사 준비".into(),
            department_id: Some(DepartmentId::generate()),
            files: vec![],
        },
        ..Default::default()
    };
    e.saved = e.draft.clone();
    assert!(!e.ready());
    assert!(e.save_label(false).contains("기기"));
    assert!(e.subject().is_none());
    e.local = None;
    assert!(e.ready());
}

#[test]
fn editing_while_saving_preserves_input_and_invalidates_precheck() {
    let mut e = Editor {
        draft: Draft {
            title: "행사".into(),
            body: "장소".into(),
            department_id: Some(DepartmentId::generate()),
            files: vec![],
        },
        ..Default::default()
    };
    let sent = e.draft.clone();
    e.draft.body.push_str(" 변경");
    e.saved(DocumentId::generate(), 1, sent, 100);
    assert_eq!(e.draft.body, "장소 변경");
    assert!(e.dirty() && !e.ready());
    e.saved(DocumentId::generate(), 2, e.draft.clone(), 106);
    assert!(e.subject().is_none());
    e.checked = true;
    assert!(e.ready());
    let h = e.checks(false);
    assert!(h.find("규칙 검사") < h.find("AI 의견") && h.contains("pc-doc"));
    assert_eq!(
        serde_json::json!(e.subject()),
        serde_json::json!({"kind":"document","id":e.id,"revision":2})
    );
    e.draft.title.push('2');
    assert!(!e.ready());
    assert!(
        e.subject().is_none()
            && e.checks(false)
                .contains(r#"id="review-send" class="primary" disabled"#)
    );
    e.draft.title = "글".repeat(201);
    assert!(!e.complete());
    e.draft.title = "행사".into();
    e.draft.body = "   ".into();
    assert!(!e.complete());
}

fn proposal(me: Member) -> File {
    let author = Member {
        user_id: UserId::generate(),
        role: Role::DeptLead,
        department_id: Some(DepartmentId::generate()),
        ..me
    };
    let draft = Draft {
        title: "<기획서>".into(),
        body: "**본문**".into(),
        department_id: author.department_id,
        files: vec![],
    };
    let Ok(mut doc) = Document::new(DocumentId::generate(), &author, draft) else {
        unreachable!()
    };
    let book = Delegations::new(me.org_id, me.term_id, 40);
    let Ok(target) = doc.submit(&book, &author, DocumentVersionId::generate()) else {
        unreachable!()
    };
    let Ok(file) = serde_json::from_value(json!({
        "id":doc.id(),"revision":2,"author":doc.author(),"author_name":"<img>","kind":"plan",
        "status":"InReview","title":"<기획서>","department":"기획부","department_id":author.department_id,
        "number":1,"submitted_at":40,"target":target,"pending_as":"President",
        "positions":["President","VicePresident"],"decisions":["Pending","Pending"],
        "versions":doc.versions(),"comments":[],"names":{}
    })) else {
        unreachable!()
    };
    file
}

#[test]
fn server_targets_drive_tabs_and_decision_controls() {
    let Account::Server(mut a) = fixture(Role::President, false) else {
        unreachable!()
    };
    let me = a.space.profile.member;
    let mut file = proposal(me);
    assert!(file.item.in_tab(0, me.user_id));
    assert!(file.item.in_tab(1, me.user_id));
    assert!(!file.item.in_tab(4, me.user_id));
    assert!(file.item.in_tab(4, file.item.author));
    assert!(!file.item.pending(file.item.author));
    assert!(!file.can_correct(me.user_id));
    assert!(a.reviews.open(file, me.user_id).is_ok());
    assert!(a.reviews.panel(&a.space).1.contains("review-approve"));
    let html = a.reviews.main(&a.space, true);
    assert!(!html.contains("<img>") && html.contains("&lt;기획서&gt;"));
    #[cfg(feature = "mobile")]
    {
        assert!(html.contains(r#"id="review-reject""#));
        assert!(html.contains("기기 잠금"));
        assert!(!html.contains(r#"id="review-approve" class="primary" disabled"#));
        assert!(!html.contains(r#"id="review-panel""#));
    }
    file = proposal(me);
    file.item.pending_as = None;
    assert!(a.reviews.open(file, me.user_id).is_ok());
    assert!(!a.reviews.panel(&a.space).1.contains("review-approve"));
    assert!(!a.reviews.main(&a.space, false).contains("review-reject"));
    let mut stale = proposal(me);
    if let Some(t) = &mut stale.item.target {
        t.round = 2;
    }
    assert!(a.reviews.open(stale, me.user_id).is_err());
}
#[test]
fn delegate_must_choose_when_two_capacities_are_available() {
    let Account::Server(mut a) = fixture(Role::Treasurer, false) else {
        unreachable!()
    };
    let me = a.space.profile.member;
    let mut f = proposal(me);
    f.item.pending_as = Some(ApproverKind::DeptLead);
    f.item.delegation_id = Some(DelegationId::generate());
    f.item.delegate_for = Some(Role::VicePresident);
    assert!(a.reviews.open(f, me.user_id).is_ok());
    let panel = a.reviews.panel(&a.space).1;
    assert!(panel.contains("review-as") && panel.contains("부학회장 대행"));
    a.reset();
    assert!(a.reviews.file.is_none() && a.reviews.rows.is_empty());
}

use super::*;
use serde_json::json;
#[test]
fn ocr_suggestions_are_editable_and_checked() {
    let got = suggestions(&[
        "상호명 : 학교매점".into(),
        "2026.3.12 12:00".into(),
        "합 계 12,345원".into(),
    ]);
    assert_eq!(got, ["2026-03-12", "학교매점", "12345"]);
    assert!(suggestions(&["2026.2.29".into()])[0].is_empty());
    assert!(upload_form().contains("rc-verified"));
    assert!(delta("1000", "1,500").contains("추가 공동 결재"));
    assert!(delta("1500", "1,000").contains("절감"));
}
#[test]
fn roles_reviews_and_paper_index_are_distinct() -> Result<(), serde_json::Error> {
    let x = ExpenseId::generate();
    let r = ReceiptId::generate();
    let row = json!({"id":r,"expense_id":x,"status":"Submitted","title":"행사","department":"기획부","line":"준비물",
        "approved":"1000","amount":"1000","number":"2026-0001","mine":true,"electronic":true,"vendor":"<img>",
        "spent_on":"2026-05-20","duplicate":true,"late":true,"delivered":true,"ready":false,"filename":"영수증.pdf","hash":"aa"});
    let s: Settlement = serde_json::from_value(
        json!({"id":x,"title":"행사","department":"기획부","line":"준비물","semester":1,"purpose":"준비",
        "planned_on":"2026-05-20","payment":"card","approved":"1000","can_submit":true,"receipts":[row]}),
    )?;
    assert_eq!(s.id, x);
    assert!(s.render().contains("rc-settle"));
    let mut q: Queue = serde_json::from_value(
        json!({"receipts":[row],"can_check":true,"can_inspect":true,"rotate":false,
        "binders":[{"id":"b","semester":1,"volume":1,"location":"창고"}],"inspections":[]}),
    )?;
    let own = comparison(&q, &q.receipts[0]);
    assert!(
        !own.contains("rc-confirm")
            && !own.contains("rc-mismatch")
            && own.contains("다른 총무부장")
    );
    assert_eq!(q.receipts[0].expense_id, x);
    assert_eq!(q.receipts[0].filename, "영수증.pdf");
    q.receipts[0].mine = false;
    assert!(comparison(&q, &q.receipts[0]).contains("rc-confirm"));
    assert!(q.render(0).contains("&lt;img&gt;"));
    q.rotate = true;
    assert!(!comparison(&q, &q.receipts[0]).contains("rc-confirm"));
    q.receipts[0].binder_id = Some("b".into());
    q.receipts[0].status = "Confirmed".into();
    q.receipts[0].ready = true;
    assert!(comparison(&q, &q.receipts[0]).contains("rc-finalize"));
    assert!(q.print(0).is_some_and(|v| v.contains("2026-0001")));
    assert!(q.render(4).contains("색인 출력") && q.render(5).contains("무작위 추출"));
    Ok(())
}

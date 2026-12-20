use super::*;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn book() -> Result<Book> {
    let id = BudgetLineId::generate();
    Ok(serde_json::from_value(
        json!({"department":"기획부","department_id":DepartmentId::generate(),"can_submit":true,
        "lines":[{"id":id,"semester":1,"name":"행사비","remaining":"1000000"},{"id":BudgetLineId::generate(),"semester":2,"name":"마감","remaining":"0"}],
        "requests":[{"id":core_types::ExpenseId::generate(),"document_id":DocumentId::generate(),"version":DocumentVersionId::generate(),"number":1,
            "title":"<i>체육대회</i>","department":"기획부","line":"행사비","amount":"600000","planned_on":"2026-03-12",
            "payment":"advance","status":"Rejected","mine":true,"revision_data":{"reason":"수량을 다시 확인해 주세요.","purpose":"행사 운영",
            "budget_line_id":id,"disclosure":"해당 없음","quote_name":"기존.pdf",
            "items":[{"name":"생수","quantity":600,"unit_price":"1000","vendor":"매점"}]}}]}),
    )?)
}

#[test]
fn revising_requires_fresh_review_and_preserves_totals() -> Result {
    let b = book()?;
    let list = b.view();
    assert!(!list.contains("<i>") && list.contains("600,000원"));
    let mut f = Form::revise(&b.requests[0]).ok_or("revision")?;
    assert!(f.render(&b).contains("기존.pdf"));
    f.step = 1;
    assert!(f.render(&b).contains("disabled"));
    f.step = 2;
    assert!(f.render(&b).contains("expense-qty-0"));
    f.step = 3;
    assert!(f.render(&b).contains("공동 과제"));
    f.step = 4;
    assert!(f.render(&b).contains("400,000원"));
    let body = f.payload(&b)?;
    assert_eq!(body["total"], "600000");
    assert_eq!(
        body["revises"]["document_id"],
        json!(b.requests[0].document_id)
    );
    assert!(body["quote"].is_null());
    Ok(())
}
#[test]
fn advice_only_includes_the_fields_needed_to_check_the_expense() -> Result {
    let b = book()?;
    let mut f = Form::revise(&b.requests[0]).ok_or("revision")?;
    assert!(f.subject(&b).is_none());
    f.step = 3;
    f.quote = Some(Attachment {
        name: "private.pdf".into(),
        data: "YWJj".into(),
    });
    assert_eq!(
        json!(f.subject(&b)),
        json!({"kind":"expense","title":"<i>체육대회</i>","purpose":"행사 운영",
        "planned_on":"2026-03-12","budget_line_id":b.lines[0].id,"item_names":["생수"],"has_quote":true})
    );
    let html = f.render(&b);
    assert!(html.contains("pc-cost") && html.find("규칙 검사") < html.find("AI 의견"));
    f.rows[0].quantity = "1001".into();
    assert!(f.subject(&b).is_none());
    f.rows[0].quantity = "100".into();
    f.disclosure.clear();
    assert!(f.subject(&b).is_none());
    Ok(())
}

#[test]
fn zero_balance_overdraft_and_empty_disclosure_block_submission() -> Result {
    let b = book()?;
    let mut f = Form::revise(&b.requests[0]).ok_or("revision")?;
    f.selected = Some(b.lines[1].id);
    assert!(f.check(&b, 1).is_err());
    f.selected = Some(b.lines[0].id);
    f.rows[0].quantity = "1001".into();
    assert!(f.check(&b, 2).is_err_and(|s| s.contains("1,000원 초과")));
    f.rows[0].quantity = "1000".into();
    f.disclosure.clear();
    assert!(f.check(&b, 2).is_ok() && f.payload(&b).is_err());
    Ok(())
}

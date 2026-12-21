use super::*;
use serde_json::json;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn snapshot() -> Result<Desk> {
    let department = DepartmentId::generate();
    let balance =
        json!({"allocated":"100000","spent":"80000","reserved":"5000","remaining":"15000"});
    let mut line = balance.clone();
    line["id"] = json!(BudgetLineId::generate());
    line["name"] = json!("<i>인쇄비</i>");
    line["department_id"] = json!(department);
    line["department"] = json!("기획부");
    let mut period = balance;
    period["semester"] = json!(1);
    period["revision"] = json!(1);
    period["pending"] = json!(false);
    period["lines"] = json!([line]);
    let data: Snapshot = serde_json::from_value(
        json!({"semester":1,"own_only":false,"can_propose":true,
        "departments":[{"id":department,"name":"기획부"}],"periods":[period,
        {"semester":2,"revision":0,"pending":false,"lines":[],"allocated":"0","spent":"0","reserved":"0","remaining":"0"}]}),
    )?;
    Ok(Desk {
        semester: data.semester,
        data: Some(data),
        ..Desk::default()
    })
}

#[test]
fn scoped_table_warns_at_eighty_and_renders_reversals_as_text() -> Result {
    let mut d = snapshot()?;
    let line = &d.period().ok_or("period")?.lines[0];
    assert!(!line.id.to_string().is_empty());
    let html = d.main("시험");
    #[cfg(feature = "mobile")]
    for action in [
        "budget-open",
        "lg-open",
        "bk-open",
        "cl-open",
        "expense-list-open",
    ] {
        assert!(!html.contains(action));
    }
    assert!(html.contains("budget-rate warn") && html.contains("80%") && html.contains("15,000원"));
    assert!(!html.contains("<i>"));
    let p = &mut d.data.as_mut().ok_or("data")?.periods[0];
    let b = &mut p.lines[0].balance;
    b.spent = 79999;
    assert_eq!(b.rate(), (79, "normal"));
    b.spent = 100000;
    assert_eq!(b.rate(), (100, "full"));
    b.allocated = 0;
    b.spent = 0;
    assert_eq!(b.rate(), (0, "normal"));
    p.pending = true;
    d.start();
    assert!(d.form.is_none() && !d.main("시험").contains("budget-open"));
    d.selected = Some(0);
    assert!(
        d.selected_label()
            .is_some_and(|s| s.contains("학기") && !s.contains("원"))
    );
    d.entries = Some(serde_json::from_value(
        json!([{"date":"2026-12-12","seq":"45","amount":"-3000","reversal":true,"description":"<img>"}]),
    )?);
    assert!(d.panel().contains("−3,000원") && d.panel().contains("&lt;img&gt;"));
    Ok(())
}
#[test]
fn amendments_submit_only_changed_amounts_above_the_committed_floor() -> Result {
    let mut d = snapshot()?;
    d.start();
    let form = d.form.as_mut().ok_or("form")?;
    form.reason = "수량 조정".into();
    assert!(d.preview().is_err());
    d.form.as_mut().ok_or("form")?.amounts[0] = "84,999원".into();
    assert!(d.preview().is_err());
    d.form.as_mut().ok_or("form")?.amounts[0] = "85,000".into();
    let (body, html) = d.preview()?;
    assert_eq!(body["lines"][0]["amount"], "85000");
    assert_eq!(body["revision"], 1);
    assert!(html.contains("100,000원 → 85,000원"));
    Ok(())
}
#[test]
fn new_lines_preserve_large_won_and_reject_duplicate_names() -> Result {
    let mut d = snapshot()?;
    d.semester = 2;
    d.start();
    let department = d.data.as_ref().ok_or("data")?.departments[0].id.to_string();
    let row = || editor::Row {
        department: department.clone(),
        name: "자료 <제작>".into(),
        amount: "9007199254740993".into(),
    };
    let f = d.form.as_mut().ok_or("form")?;
    f.rows[0] = row();
    f.reason = "행사 자료 인쇄".into();
    assert!(d.edit().ok_or("editor")?.contains("자료 &lt;제작&gt;"));
    let (body, html) = d.preview()?;
    assert_eq!(body["lines"][0]["amount"], "9007199254740993");
    assert!(html.contains("9,007,199,254,740,993원"));
    d.form.as_mut().ok_or("form")?.rows.push(row());
    assert!(d.preview().is_err());
    d.data.as_mut().ok_or("data")?.can_propose = false;
    assert!(!d.main("시험").contains("budget-open"));
    Ok(())
}

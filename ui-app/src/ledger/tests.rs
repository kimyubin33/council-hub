#![allow(clippy::unwrap_used)]
use super::*;
use serde_json::json;
use std::io::{Cursor, Read};

fn desk() -> Result<Desk, serde_json::Error> {
    let x = JournalEntryId::generate();
    let y = JournalEntryId::generate();
    let mut rows = Vec::new();
    for n in (1..=54).rev() {
        let id = match n {
            1 => x,
            2 => y,
            _ => JournalEntryId::generate(),
        };
        rows.push(json!({"id":id,"seq":n.to_string(),"date":if n==1{"2026-05-21"}else{"2026-06-01"},
            "description":if n==1{"=1+2 <사진> & \"원본\""}else{"정정 사유"},"title":"행사 결의","version":1,
            "income":"0","expense":if n==1{"10000"}else{"-10000"},"balance":"9007199254740993",
            "department_id":null,"department":"기획부","line":"인쇄비","semester":1,
            "numbers":["2026-0123"],"original_id":if n==2{Some(x)}else{None},"original_seq":"1",
            "reverse_id":if n==1{Some(y)}else{None},"reverse_seq":"2"}));
    }
    let book = serde_json::from_value(json!({"today":"2026-06-02","rows":rows}))?;
    Ok(Desk {
        book: Some(book),
        ..Default::default()
    })
}

#[test]
fn filters_keep_history_balances_and_offset_signs() -> Result<(), serde_json::Error> {
    let mut d = desk()?;
    assert!(d.main("현 임기").contains("lg-next"));
    d.filter.query = "0123".into();
    d.filter.min = "10,000원".into();
    d.filter.max = "10000".into();
    d.filter.end = "2026-05-31".into();
    assert_eq!(d.filtered().unwrap().len(), 1);
    let html = d.results();
    assert!(html.contains("9,007,199,254,740,993") && html.contains("정정됨"));
    assert!(html.contains("&lt;사진&gt;") && !html.contains("<사진>"));
    d.filter.start = "2026-06-02".into();
    assert!(d.filtered().is_err());
    d.filter = Filter {
        min: "10001".into(),
        max: "10".into(),
        ..Default::default()
    };
    assert!(d.filtered().is_err());
    d.filter = Filter {
        query: "정정 사유".into(),
        ..Default::default()
    };
    assert_eq!(d.filtered().unwrap().len(), 53);
    assert_eq!(
        String::from_utf8(export::csv(&d.filtered().unwrap()))
            .unwrap()
            .lines()
            .count(),
        54
    );
    assert!(d.results().contains("-10,000"));
    Ok(())
}

#[test]
fn spreadsheet_exports_preserve_large_won_and_literal_titles()
-> Result<(), Box<dyn std::error::Error>> {
    let mut d = desk()?;
    d.filter.query = "사진".into();
    let rows = d.filtered()?;
    let csv = String::from_utf8(export::csv(&rows))?;
    assert!(csv.starts_with('\u{feff}'));
    assert!(csv.contains("'=1+2") && csv.contains("\"\"원본\"\"") && !csv.contains("정정 사유"));
    let mut zip = zip::ZipArchive::new(Cursor::new(export::xlsx(&rows)?))?;
    let mut sheet = String::new();
    zip.by_name("xl/worksheets/sheet1.xml")?
        .read_to_string(&mut sheet)?;
    assert!(sheet.contains("=1+2 &lt;사진&gt; &amp;") && !sheet.contains("<f>"));
    assert!(sheet.contains("<v>10000</v>") && sheet.contains("9007199254740993</t>"));
    Ok(())
}

#[test]
fn panel_and_verify_are_scoped_to_the_chosen_row() -> Result<(), serde_json::Error> {
    let mut d = desk()?;
    let x = d.book.as_ref().unwrap().rows.last().unwrap().id;
    d.select(x);
    d.detail = Some(serde_json::from_value(
        json!({"id":x,"can_reverse":false,"hash":"hash","prev_hash":"prev",
        "created_by":"총무","created_at":"2026-05-21","documents":[],"receipts":[],"lines":[]}),
    )?);
    let html = d.panel();
    assert!(html.contains("정정 전표") && !html.contains("lg-reverse"));
    assert_eq!(d.page, 1);
    assert!(d.correction().is_none());
    let paper: Paper = serde_json::from_value(
        json!({"title":"기록","number":1,"steps":[],"body":"확인 <script>test</script>"}),
    )?;
    assert!(!paper.content().contains("<script>"));
    d.proof = Proof::parse(&json!({"ok":false,"first":"75"}));
    assert!(d.proof_html().contains("75번 기록부터 불일치"));
    d.proof = Proof::parse(&json!({"ok":true,"count":"1284","seals":1}));
    assert!(d.proof_html().contains("정상 (1,284건)"));
    Ok(())
}

#[test]
fn failed_verification_cannot_look_valid_or_allow_a_reversal() -> Result<(), serde_json::Error> {
    assert!(Proof::parse(&json!({"ok":false,"count":"123","seals":1})).is_none());
    assert!(Proof::parse(&json!({"ok":true,"count":"bad","seals":1})).is_none());
    let mut d = desk()?;
    let id = d.book.as_ref().unwrap().rows[0].id;
    d.select(id);
    d.detail = Some(serde_json::from_value(json!({"id":id,"can_reverse":true,
        "hash":"hash","prev_hash":"prev","created_by":"총무","created_at":"2026-06-01",
        "documents":[],"receipts":[],"lines":[]}))?);
    assert!(d.panel().contains("lg-reverse") && d.correction().is_some());
    d.proof = Proof::parse(&json!({"ok":false,"first":"1"}));
    assert!(!d.panel().contains("lg-reverse") && d.correction().is_none());
    Ok(())
}

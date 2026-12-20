use super::*;
use serde_json::json;

#[test]
fn mapped_csv_checks_currency_dates_reverse_order_and_hidden_columns() -> Result<(), String> {
    let csv = "\u{feff}시험 은행\r\n적요,출금,입금,잔액,거래일,미사용\r\n\"차, 간식\",\"1,000\",-,500,2026.5.10,계좌정보\r\n회비,,1500,1500,20260509,계좌정보";
    let g = import::read("demo.csv", csv.as_bytes())?;
    let c = import::guess(&g);
    assert_eq!(c.fields, [4, 2, 1, 3, 0]);
    let file = import::map(&g, "시험".into(), c)?;
    assert_eq!(file.rows[1].delta, "-1000");
    assert_eq!(file.rows[0].date, "2026-05-09");
    assert!(!json!(file).to_string().contains("계좌정보"));
    let (bytes, _, _) = encoding_rs::EUC_KR.encode(csv.trim_start_matches('\u{feff}'));
    assert_eq!(g, import::read("demo.csv", &bytes)?);
    Ok(())
}
#[test]
fn malformed_file_never_silently_drops_a_transaction() -> Result<(), String> {
    let c = Columns {
        fields: [0, 1, 2, 3, 4],
        skip: 0,
    };
    for s in [
        "2026-02-30,50,,50,적요",
        "2026-01-10,100,10,20,적요",
        "2026-02-01,0,,0,적요",
        "2026-02-01,0.1,,50,적요",
        "2026-01-01,10,,10,입금\n2026-01-02,,5,6,누락",
    ] {
        let g = import::read("s.csv", s.as_bytes())?;
        assert!(import::map(&g, "학교".into(), c.clone()).is_err());
    }
    assert!(import::read("s.xlsx", b"invalid").is_err());
    Ok(())
}

#[test]
fn public_summary_and_private_review_are_separate() -> Result<(), serde_json::Error> {
    let id = StatementId::generate();
    let entry = JournalEntryId::generate();
    let index: Overview = serde_json::from_value(
        json!({"edit":false,"cashier":false,"today":"2026-12-19",
        "presets":[],"months":[{"id":id,"month":"2026-12","operator":"총무","updated":"오늘","revision":2,
        "closed":false,"total":2,"noted":0,"paired":1,"pending":1,"unpaired":0,"bank_balance":"12000","book_balance":"10000","difference":"2000"}]}),
    )?;
    assert_eq!(index.today, "2026-12-19");
    let mut desk = Desk {
        overview: Some(index),
        ..Desk::default()
    };
    let public = desk.main("임기");
    assert!(public.contains("차액 발생") && public.contains("2,000원"));
    assert!(!public.contains("bk-file") && !public.contains("bk-detail-"));
    let detail: Detail = serde_json::from_value(
        json!({"id":id,"bank":"시험","revision":2,"edit":true,
        "rows":[{"date":"2026-12-01","memo":"자동 거래","delta":"10000","balance":"10000"},
                {"date":"2026-12-02","memo":"<비공개>","delta":"2000","balance":"12000"}],
        "links":[{"kind":"auto","entry":entry},null],
        "postings":[{"id":entry,"seq":"1","delta":"10000","description":"회비","date":"2026-12-01"}]}),
    )?;
    assert_eq!(detail.revision, 2);
    desk.detail = Some(detail);
    let html = desk.main("임기");
    assert!(html.contains("&lt;비공개&gt;") && !html.contains("<비공개>"));
    assert!(html.find("bk-row-1") < html.find("bk-undo-0"));
    let preset: Preset =
        serde_json::from_value(json!({"bank":"학교","columns":{"fields":[4,3,2,1,0],"skip":2}}))?;
    assert!(preset.columns.valid());
    Ok(())
}

#[test]
fn excel_worksheet_values_are_read_as_literal_cells() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = crate::ledger::export::xlsx(&[])?;
    let grid = import::read("거래내역.xlsx", &bytes)?;
    assert_eq!(grid[0][1], "날짜");
    assert_eq!(grid[0][3], "적요");
    assert_eq!(grid[0].len(), 12);
    Ok(())
}

//! Exports contain the full filtered result, including rows outside the page.
//! Never place free text in formulas or coerce long decimal integers to floats.
use super::Row;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const HEADERS: [&str; 12] = [
    "순번",
    "날짜",
    "증빙 번호",
    "적요",
    "부서",
    "예산 항목",
    "수입(원)",
    "지출(원)",
    "잔액(원)",
    "연결 서류",
    "정정 구분",
    "연결 전표",
];
fn values(r: &Row) -> [String; 12] {
    [
        r.seq.clone(),
        r.date.clone(),
        r.numbers.join(", "),
        r.description.clone(),
        r.department.clone().unwrap_or_default(),
        r.item(),
        r.income.to_string(),
        r.expense.to_string(),
        r.balance.to_string(),
        r.document(),
        r.flag().into(),
        r.related()
            .map(|(_, seq, kind)| format!("{kind} {seq}번"))
            .unwrap_or_default(),
    ]
}
fn csv_text(text: &str) -> String {
    let quoted = text.replace('"', "\"\"");
    let escape = if quoted.trim_start().starts_with(['=', '+', '-', '@'])
        || quoted.starts_with(['\r', '\n', '\t'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{escape}{quoted}\"")
}
pub fn csv(rows: &[&Row]) -> Vec<u8> {
    let mut data = format!("\u{feff}{}\r\n", HEADERS.join(","));
    for r in rows {
        for (i, value) in values(r).iter().enumerate() {
            if i != 0 {
                data.push(',')
            }
            if (6..=8).contains(&i) {
                data += value
            } else {
                data += &csv_text(value)
            }
        }
        data += "\r\n"
    }
    data.into_bytes()
}

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#;
const ROOT: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="학생회 장부" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="2"><font><sz val="11"/><name val="맑은 고딕"/></font><font><b/><color rgb="FFFFFFFF"/><sz val="11"/><name val="맑은 고딕"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF253D59"/><bgColor indexed="64"/></patternFill></fill></fills>
<borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="3"><xf xfId="0" fontId="0" fillId="0" borderId="0" numFmtId="0"/>
<xf xfId="0" fontId="1" fillId="2" borderId="0" numFmtId="0" applyFont="1" applyFill="1"/>
<xf xfId="0" fontId="0" fillId="0" borderId="0" numFmtId="3" applyNumberFormat="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;

fn sheet(rows: &[&Row]) -> std::io::Result<Vec<u8>> {
    let mut xml = Vec::new();
    write!(
        xml,
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
    <sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols>"#
    )?;
    for (index, width) in [10, 16, 24, 40, 16, 28, 18, 18, 20, 36, 14, 20]
        .iter()
        .enumerate()
    {
        let i = index + 1;
        write!(
            xml,
            r#"<col min="{i}" max="{i}" width="{width}" customWidth="1"/>"#
        )?;
    }
    xml.extend_from_slice(b"</cols><sheetData>");
    let columns = std::iter::once(HEADERS.map(String::from)).chain(rows.iter().map(|r| values(r)));
    for (n, items) in columns.enumerate() {
        let line = n + 1;
        write!(xml, r#"<row r="{line}">"#)?;
        for (i, v) in items.iter().enumerate() {
            let col = char::from(b'A' + i as u8);
            if n > 0 && (6..=8).contains(&i) && v.trim_start_matches('-').len() <= 15 {
                write!(xml, r#"<c r="{col}{line}" s="2"><v>{v}</v></c>"#)?;
            } else {
                if v.encode_utf16().count() > 32767 {
                    return Err(std::io::Error::other("셀 길이 초과"));
                }
                let style = usize::from(n == 0);
                let escaped = crate::view::plain(v);
                write!(
                    xml,
                    r#"<c r="{col}{line}" t="inlineStr" s="{style}"><is><t xml:space="preserve">{escaped}</t></is></c>"#
                )?;
            }
        }
        xml.extend_from_slice(b"</row>");
    }
    write!(
        xml,
        r#"</sheetData><autoFilter ref="A1:L{}"/></worksheet>"#,
        rows.len() + 1
    )?;
    Ok(xml)
}
pub fn xlsx(rows: &[&Row]) -> Result<Vec<u8>, &'static str> {
    if rows.len() >= 1_048_576 {
        return Err("엑셀 행 한도를 넘었습니다. 기간을 줄여 주세요.");
    }
    let xml = sheet(rows).map_err(|_| "엑셀 한 셀의 길이를 초과했습니다. CSV로 내보내세요.")?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let err = "엑셀 파일을 만들지 못했습니다.";
    for (path, bytes) in [
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("xl/workbook.xml", WORKBOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", RELS.as_bytes()),
        ("xl/styles.xml", STYLES.as_bytes()),
        ("xl/worksheets/sheet1.xml", xml.as_slice()),
    ] {
        zip.start_file(path, SimpleFileOptions::default())
            .map_err(|_| err)?;
        zip.write_all(bytes).map_err(|_| err)?;
    }
    Ok(zip.finish().map_err(|_| err)?.into_inner())
}

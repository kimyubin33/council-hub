//! Local preview. Keep the workbook, file name, unmapped fields and header
//! lines out of the serialized statement.
use calamine::{Data, Reader, Xls, Xlsx};
use core_accounting::{
    bank::{Columns, MAX_COLS, MAX_ROWS, Movement, Statement, valid_text},
    expense::planned_date,
};
use core_types::Money;
use std::io::Cursor;

pub const LIMIT: usize = 5 * 1024 * 1024;
const SIZE: &str = "파일은 5MB, 거래는 2,000건, 열은 100개까지 읽을 수 있습니다.";
const EXCEL: &str = "첫 시트를 읽지 못했습니다. 암호를 해제하고 엑셀 또는 CSV로 다시 저장하세요.";
pub type Grid = Vec<Vec<String>>;
fn csv(bytes: &[u8]) -> Result<Grid, &'static str> {
    let bytes = bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes);
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => std::borrow::Cow::Borrowed(s),
        Err(_) => encoding_rs::EUC_KR
            .decode_without_bom_handling_and_without_replacement(bytes)
            .ok_or("CSV 인코딩을 UTF-8 또는 한글 Windows 형식으로 저장하세요.")?,
    };
    let delimiter = b",\t;"
        .iter()
        .copied()
        .max_by_key(|&sep| {
            text.lines()
                .take(10)
                .filter(|l| l.bytes().filter(|&b| b == sep).count() >= 4)
                .count()
        })
        .unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut grid = Vec::new();
    for line in reader.records() {
        let r = line.map_err(|_| "CSV의 따옴표와 구분 기호를 확인하세요.")?;
        if r.len() > MAX_COLS || grid.len() >= MAX_ROWS + 100 {
            return Err(SIZE);
        }
        grid.push(r.iter().map(|s| s.trim().to_owned()).collect());
    }
    Ok(grid)
}
fn cell(v: Data) -> Result<String, &'static str> {
    match v {
        Data::DateTime(dt) => {
            let (y, m, d, ..) = dt.to_ymd_hms_milli();
            Ok(format!("{y:04}-{m:02}-{d:02}"))
        }
        Data::Float(n) if !n.is_finite() || n.abs() >= 1e15 => {
            Err("엑셀의 16자리 이상 숫자는 원본 값을 텍스트 형식으로 저장하세요.")
        }
        Data::Error(_) => Err("엑셀에 오류 값이 있습니다. 원본을 확인하세요."),
        _ => Ok(v.to_string().trim().to_owned()),
    }
}
fn xlsx(bytes: &[u8]) -> Result<Grid, &'static str> {
    {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| EXCEL)?;
        if archive.len() > 512 {
            return Err(SIZE);
        }
        let mut total = 0u64;
        for i in 0..archive.len() {
            total = total.saturating_add(archive.by_index_raw(i).map_err(|_| EXCEL)?.size());
            if total > 32 * 1024 * 1024 {
                return Err(SIZE);
            }
        }
    }
    let mut file = Xlsx::new(Cursor::new(bytes)).map_err(|_| EXCEL)?;
    let name = file.sheet_names().into_iter().next().ok_or(EXCEL)?;
    let mut reader = file.worksheet_cells_reader(&name).map_err(|_| EXCEL)?;
    let mut grid = Grid::new();
    let mut remaining = 16 * 1024 * 1024usize;
    while let Some(c) = reader.next_cell().map_err(|_| EXCEL)? {
        let (r, k) = c.get_position();
        let (r, k) = (r as usize, k as usize);
        if matches!(c.get_value(), calamine::DataRef::Empty) {
            continue;
        }
        if r >= MAX_ROWS + 100 || k >= MAX_COLS {
            return Err(SIZE);
        }
        let value = cell(c.get_value().clone().into())?;
        remaining = remaining.checked_sub(value.len()).ok_or(SIZE)?;
        if grid.len() <= r {
            grid.resize_with(r + 1, Vec::new);
        }
        if grid[r].len() <= k {
            grid[r].resize(k + 1, String::new());
        }
        grid[r][k] = value;
    }
    Ok(grid)
}
pub fn read(name: &str, bytes: &[u8]) -> Result<Grid, &'static str> {
    if bytes.len() > LIMIT {
        return Err(SIZE);
    }
    let mut grid = match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "csv" => csv(bytes)?,
        "xlsx" => xlsx(bytes)?,
        "xls" => {
            let mut file = Xls::new(Cursor::new(bytes)).map_err(|_| EXCEL)?;
            let sheet = file
                .worksheet_range_at(0)
                .ok_or(EXCEL)?
                .map_err(|_| EXCEL)?;
            if sheet.height() > MAX_ROWS + 100 || sheet.width() > MAX_COLS {
                return Err(SIZE);
            }
            sheet
                .rows()
                .map(|r| r.iter().cloned().map(cell).collect())
                .collect::<Result<_, _>>()?
        }
        _ => return Err("CSV, XLSX 또는 XLS 파일을 선택하세요."),
    };
    let width = grid.iter().map(Vec::len).max().unwrap_or_default();
    if width < 5 {
        return Err("날짜·입금·출금·잔액·적요 다섯 열이 필요합니다.");
    }
    for row in &mut grid {
        row.resize(width, String::new());
    }
    Ok(grid)
}
pub fn guess(g: &Grid) -> Columns {
    for (i, row) in g.iter().take(5).enumerate() {
        let names = ["일자", "입금", "출금", "잔액", "적요"];
        let mut fields = [0; 5];
        let mut hits = 0;
        for (k, word) in names.iter().enumerate() {
            if let Some(col) = row.iter().position(|v| {
                v.contains(word)
                    || match k {
                        0 => v.contains("날짜") || v.contains("거래일"),
                        1 => v.contains("맡기신") || v.contains("수입"),
                        2 => v.contains("찾으신") || v.contains("지출"),
                        4 => v.contains("내용") || v.contains("메모"),
                        _ => false,
                    }
            }) {
                fields[k] = col;
                hits += 1;
            }
        }
        if hits == 5 {
            return Columns {
                fields,
                skip: i + 1,
            };
        }
    }
    Columns {
        fields: [0, 1, 2, 3, 4],
        skip: 1,
    }
}
fn date(raw: &str) -> Option<String> {
    let raw = raw.trim().split([' ', 'T']).next()?;
    let text = if raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &raw[..4], &raw[4..6], &raw[6..])
    } else {
        let parts = raw.split(['-', '.', '/']).collect::<Vec<_>>();
        if parts.len() != 3
            || parts[0].len() != 4
            || parts
                .iter()
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        format!("{}-{:0>2}-{:0>2}", parts[0], parts[1], parts[2])
    };
    planned_date(&text).map(|_| text)
}
fn amount(s: &str, balance: bool) -> Option<i64> {
    let s = s.trim();
    if !balance && (s.is_empty() || s == "-") {
        return Some(0);
    }
    let negative = balance && s.starts_with('-');
    let digits = if negative { &s[1..] } else { s };
    let n = digits
        .strip_prefix('₩')
        .unwrap_or(digits)
        .trim()
        .parse::<Money>()
        .ok()?
        .won();
    Some(if negative { -n } else { n })
}
pub fn map(g: &Grid, bank: String, columns: Columns) -> Result<Statement, String> {
    if !valid_text(&bank, 40) {
        return Err("은행 이름을 40자 이내로 입력하세요.".into());
    }
    let rows = movements(g, &columns)?;
    let mut s = Statement {
        bank,
        columns,
        rows,
    };
    if s.month().is_none() {
        s.rows.reverse();
        if s.month().is_none() {
            return Err("한 달치 내역을 거래 순서대로 준비하세요. 거래별 잔액과 입출금 열이 맞는지 확인하세요.".into());
        }
    }
    Ok(s)
}

pub fn movements(g: &Grid, columns: &Columns) -> Result<Vec<Movement>, String> {
    if !columns.valid() {
        return Err("다섯 항목에 서로 다른 열을 지정하고 시작 행을 확인하세요.".into());
    }
    let mut rows = Vec::new();
    for (i, line) in g.iter().enumerate().skip(columns.skip) {
        if line.iter().all(String::is_empty) {
            continue;
        }
        let [d, inc, out, bal, memo] = columns
            .fields
            .map(|n| line.get(n).map_or("", String::as_str));
        let error = |s: &str| format!("{}행의 {s}을 확인하세요.", i + 1);
        let date = date(d).ok_or_else(|| error("거래일"))?;
        let income = amount(inc, false).ok_or_else(|| error("입금액"))?;
        let expense = amount(out, false).ok_or_else(|| error("출금액"))?;
        if (income == 0) == (expense == 0) {
            return Err(format!(
                "{}행에는 입금 또는 출금 중 한쪽에만 금액이 있어야 합니다.",
                i + 1
            ));
        }
        let balance = amount(bal, true).ok_or_else(|| error("잔액"))?;
        let memo = memo.split_whitespace().collect::<Vec<_>>().join(" ");
        if !memo.is_empty() && !valid_text(&memo, 200) {
            return Err(error("적요 길이(최대 200자)"));
        }
        rows.push(Movement {
            date,
            delta: (income - expense).to_string(),
            balance: balance.to_string(),
            memo,
        });
    }
    if rows.is_empty() {
        return Err("거래가 없습니다. 첫 거래 행을 확인하세요.".into());
    }
    if rows.len() > MAX_ROWS {
        return Err(SIZE.into());
    }
    Ok(rows)
}

//! A4 tables and approval transcripts, with embedded Korean glyphs.
use super::*;
use krilla::{
    Document as Pdf,
    color::rgb,
    geom::{PathBuilder, Point, Rect},
    page::PageSettings,
    paint::Fill,
    text::{Font, TextDirection},
};
use rust_xlsxwriter::{Color, Format, Workbook, XlsxError};

const FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/nanumgothic/NanumGothic-Regular.ttf"
));
const NAVY: [u8; 3] = [22, 50, 75];
const TEAL: [u8; 3] = [11, 110, 104];
const MUTED: [u8; 3] = [76, 100, 116];
const WHITE: [u8; 3] = [255, 255, 255];
const PALE: [u8; 3] = [234, 243, 245];
fn won(n: &str) -> String {
    let digits = n.trim_start_matches('-');
    let mut s = if n.starts_with('-') {
        "-".to_owned()
    } else {
        String::new()
    };
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            s.push(',')
        }
        s.push(c)
    }
    s
}
struct Label {
    x: f32,
    y: f32,
    size: f32,
    text: String,
    color: [u8; 3],
}
struct Page {
    ink: Vec<Label>,
    bands: Vec<(f32, f32, [u8; 3])>,
    y: f32,
}
impl Page {
    fn new() -> Self {
        Self {
            ink: vec![],
            bands: vec![],
            y: 120.,
        }
    }
    fn label(&mut self, x: f32, y: f32, size: f32, color: [u8; 3], s: &str) {
        self.ink.push(Label {
            x,
            y,
            size,
            color,
            text: s.to_owned(),
        });
    }
}
struct Layout {
    face: ttf_parser::Face<'static>,
    pages: Vec<Page>,
    page: Page,
    title: String,
    subtitle: String,
}
impl Layout {
    fn new(title: &str, subtitle: &str) -> AuthResult<Self> {
        Ok(Self {
            face: ttf_parser::Face::parse(FONT, 0).map_err(|_| INTERNAL)?,
            pages: vec![],
            page: Page::new(),
            title: title.into(),
            subtitle: subtitle.into(),
        })
    }
    fn width(&self, c: char, size: f32) -> f32 {
        let em = self.face.units_per_em();
        f32::from(
            self.face
                .glyph_index(c)
                .and_then(|g| self.face.glyph_hor_advance(g))
                .unwrap_or(em),
        ) * size
            / f32::from(em)
    }
    fn wrap(&self, s: &str, max: f32, size: f32) -> Vec<(String, f32)> {
        let mut v = Vec::new();
        let mut part = String::new();
        let mut w = 0.;
        for c in s.chars() {
            let c = if c.is_control() { ' ' } else { c };
            let next = self.width(c, size);
            if w + next > max {
                v.push((std::mem::take(&mut part), w));
                w = 0.;
            }
            part.push(c);
            w += next;
        }
        v.push((part, w));
        v
    }
    fn space(&mut self, height: f32) -> bool {
        if self.page.y + height > 778. {
            self.pages
                .push(std::mem::replace(&mut self.page, Page::new()));
            true
        } else {
            false
        }
    }
    fn heading(&mut self, s: &str) {
        self.space(84.);
        self.page.label(42., self.page.y + 16., 13., TEAL, s);
        self.page.y += 28.;
    }
    fn paragraph(&mut self, s: &str) {
        for raw in s.lines() {
            for (line, _) in self.wrap(raw, 504., 10.) {
                self.space(16.);
                self.page.label(43., self.page.y + 12., 10., NAVY, &line);
                self.page.y += 16.;
            }
        }
        self.page.y += 5.;
    }
    fn table(&mut self, widths: &[f32], names: &[&str], numbers: &[usize], rows: Vec<Vec<String>>) {
        let header = |page: &mut Page| {
            page.bands.push((page.y, 23., NAVY));
            let mut x = 42.;
            for (i, t) in names.iter().enumerate() {
                page.label(x + 6., page.y + 15., 9., WHITE, t);
                x += widths[i];
            }
            page.y += 23.;
        };
        self.space(48.);
        header(&mut self.page);
        for (i, row) in rows.iter().enumerate() {
            let wrapped: Vec<_> = row
                .iter()
                .zip(widths)
                .map(|(s, w)| self.wrap(s, w - 13., 9.))
                .collect();
            let height = wrapped.iter().map(Vec::len).max().unwrap_or(1) as f32 * 13. + 11.;
            if self.space(height) {
                header(&mut self.page);
            }
            let top = self.page.y;
            if i % 2 == 0 {
                self.page.bands.push((top, height, PALE))
            }
            let mut x = 42.;
            for (j, lines) in wrapped.iter().enumerate() {
                for (k, (text, w)) in lines.iter().enumerate() {
                    let left = if numbers.contains(&j) {
                        x + widths[j] - 7. - w
                    } else {
                        x + 6.
                    };
                    self.page
                        .label(left, top + 15. + k as f32 * 13., 9., NAVY, text);
                }
                x += widths[j];
            }
            self.page.y += height;
        }
        self.page.y += 12.;
    }
    fn finish(mut self) -> AuthResult<Vec<u8>> {
        self.pages.push(self.page);
        let count = self.pages.len();
        let mut pdf = Pdf::new();
        let font = Font::new(FONT.to_vec().into(), 0).ok_or(INTERNAL)?;
        let fill = |[r, g, b]: [u8; 3]| {
            Some(Fill {
                paint: rgb::Color::new(r, g, b).into(),
                ..Default::default()
            })
        };
        for (n, mut content) in self.pages.into_iter().enumerate() {
            let mut page = pdf.start_page_with(PageSettings::from_wh(595., 842.).ok_or(INTERNAL)?);
            let mut canvas = page.surface();
            content.label(42., 40., 9., TEAL, "학생회   /   회계 기록");
            content.label(42., 72., 22., NAVY, &self.title);
            content.label(42., 96., 10., MUTED, &self.subtitle);
            content.label(42., 808., 9., MUTED, "학생회 회계");
            content.label(497., 808., 9., NAVY, &format!("{} / {count}", n + 1));
            content.bands.extend([(108., 1.5, TEAL), (788., 1., PALE)]);
            for (y, h, color) in content.bands {
                let mut p = PathBuilder::new();
                p.push_rect(Rect::from_xywh(42., y, 511., h).ok_or(INTERNAL)?);
                canvas.set_fill(fill(color));
                canvas.draw_path(&p.finish().ok_or(INTERNAL)?);
            }
            for l in content.ink {
                if !l.text.trim().is_empty() {
                    canvas.set_fill(fill(l.color));
                    canvas.draw_text(
                        Point::from_xy(l.x, l.y),
                        font.clone(),
                        l.size,
                        &l.text,
                        false,
                        TextDirection::Auto,
                    );
                }
            }
            canvas.finish();
            page.finish();
        }
        pdf.finish().map_err(|_| INTERNAL)
    }
}

pub(super) fn approval(title: &str, body: &str, signatures: &str) -> AuthResult<Vec<u8>> {
    let mut p = Layout::new("결재 서류", "승인된 문서와 결재 기록")?;
    p.heading("문서 제목");
    p.paragraph(title);
    p.heading("공동 결재");
    p.paragraph(signatures);
    // Finance forms mark generated section titles with **. Preserve all
    // user-entered text, including the indented lines in an explanation.
    for line in body.lines().filter(|s| !s.is_empty()) {
        if let Some((label, value)) = line.strip_prefix("**").and_then(|s| s.split_once("**")) {
            p.heading(label);
            if !value.trim().is_empty() {
                p.paragraph(value.trim());
            }
        } else {
            p.paragraph(line);
        }
    }
    p.finish()
}
pub(super) fn pdf(r: &Report, public: bool) -> AuthResult<Vec<u8>> {
    let title = if public {
        "학생회 결산 요약"
    } else {
        "학생회 결산서"
    };
    let mut p = Layout::new(
        title,
        &format!("{}  ~  {}      |      단위 원", r.from, r.to),
    )?;
    p.heading("수입과 지출");
    p.table(
        &[171., 170., 170.],
        &["수입", "지출", "순증감"],
        &[0, 1, 2],
        vec![vec![won(&r.income), won(&r.expense), won(&r.net)]],
    );
    p.paragraph(&format!(
        "전표 {}건   ·   증빙 {}건   ·   원본 분실 공동 승인 {}건",
        r.entries,
        r.receipts.len(),
        r.losses()
    ));
    if public {
        // Only aggregate integers and validated dates enter this branch.
        p.heading("학기별 예산 집행");
        let mut summary = Vec::new();
        for semester in [1, 2] {
            let mut totals = [0i128; 3];
            let mut present = false;
            for line in r.lines.iter().filter(|l| l.semester == semester) {
                present = true;
                for (n, s) in totals
                    .iter_mut()
                    .zip([&line.budget, &line.spent, &line.balance])
                {
                    *n = n
                        .checked_add(s.parse().map_err(|_| INTERNAL)?)
                        .ok_or(INTERNAL)?;
                }
            }
            if present {
                summary.push(vec![
                    format!("{semester}학기"),
                    won(&totals[0].to_string()),
                    won(&totals[1].to_string()),
                    won(&totals[2].to_string()),
                ]);
            }
        }
        p.table(
            &[82., 143., 143., 143.],
            &["학기", "확정 예산", "기간 집행", "종료일 잔액"],
            &[1, 2, 3],
            summary,
        );
    } else {
        p.heading("예산 대비 집행");
        p.table(
            &[118., 111., 94., 94., 94.],
            &[
                "학기 / 부서",
                "예산 항목",
                "확정 예산",
                "기간 집행",
                "종료일 잔액",
            ],
            &[2, 3, 4],
            r.lines
                .iter()
                .map(|l| {
                    vec![
                        format!("{}학기 / {}", l.semester, l.department),
                        l.name.clone(),
                        won(&l.budget),
                        won(&l.spent),
                        won(&l.balance),
                    ]
                })
                .collect(),
        );
    }
    p.paragraph("잔액은 확정 예산에서 종료일까지의 누적 집행액을 뺀 금액입니다. 정정 전표는 해당 거래의 반대 금액으로 반영합니다.");
    if !public {
        p.heading("증빙 목록");
        if r.receipts.is_empty() {
            p.paragraph("해당 기간에 기장한 증빙이 없습니다.")
        } else {
            p.table(
                &[91., 84., 60., 100., 92., 84.],
                &["증빙 번호", "사용일", "전표", "금액", "원본 상태", "증빙철"],
                &[2, 3],
                r.receipts
                    .iter()
                    .map(|v| {
                        vec![
                            v.number.clone(),
                            v.day.clone(),
                            v.seq.clone(),
                            won(&v.amount),
                            if v.lost { "분실 승인" } else { "확인" }.into(),
                            v.binder.clone(),
                        ]
                    })
                    .collect(),
            );
        }
        p.paragraph("증빙은 원전표 기준으로 한 번씩 표시합니다. 정정 후에는 증빙 합계와 순지출이 다를 수 있습니다.");
    }
    p.finish()
}

fn sheet(
    w: &mut Workbook,
    name: &str,
    headers: &[&str],
    rows: Vec<Vec<String>>,
    numbers: &[usize],
) -> Result<(), XlsxError> {
    let s = w.add_worksheet();
    s.set_name(name)?;
    let head = Format::new()
        .set_bold()
        .set_font_color(Color::White)
        .set_background_color(Color::RGB(0x16324B));
    let amount = Format::new().set_num_format("#,##0;[Red]-#,##0;0");
    let wrap = Format::new().set_text_wrap();
    s.set_row_height(0, 25.)?;
    for (i, title) in headers.iter().enumerate() {
        s.set_column_width(i as u16, if numbers.contains(&i) { 21. } else { 26. })?;
        s.write_string_with_format(0, i as u16, *title, &head)?;
    }
    for (i, line) in rows.iter().enumerate() {
        let n = (i + 1) as u32;
        s.set_row_height(
            n,
            if line.iter().any(|v| v.chars().count() > 14) {
                78.
            } else {
                24.
            },
        )?;
        for (j, value) in line.iter().enumerate() {
            let c = j as u16;
            if numbers.contains(&j)
                && value.trim_start_matches('-').len() <= 15
                && let Ok(v) = value.parse::<i64>()
            {
                s.write_number_with_format(n, c, v as f64, &amount)?;
            } else {
                s.write_string_with_format(n, c, value, &wrap)?;
            }
        }
    }
    s.set_freeze_panes(1, 0)?;
    if !rows.is_empty() {
        s.autofilter(0, 0, rows.len() as u32, headers.len() as u16 - 1)?;
    }
    Ok(())
}
pub(super) fn xlsx(r: &Report) -> AuthResult<Vec<u8>> {
    let mut w = Workbook::new();
    sheet(
        &mut w,
        "결산 요약",
        &[
            "시작일",
            "종료일",
            "수입(원)",
            "지출(원)",
            "순증감(원)",
            "전표 수",
            "원본 분실 승인 수",
        ],
        vec![vec![
            r.from.clone(),
            r.to.clone(),
            r.income.clone(),
            r.expense.clone(),
            r.net.clone(),
            r.entries.to_string(),
            r.losses().to_string(),
        ]],
        &[2, 3, 4, 5, 6],
    )
    .map_err(|_| INTERNAL)?;
    sheet(
        &mut w,
        "예산 대비 집행",
        &[
            "학기",
            "부서",
            "예산 항목",
            "확정 예산(원)",
            "기간 집행(원)",
            "종료일 잔액(원)",
        ],
        r.lines
            .iter()
            .map(|l| {
                vec![
                    l.semester.to_string(),
                    l.department.clone(),
                    l.name.clone(),
                    l.budget.clone(),
                    l.spent.clone(),
                    l.balance.clone(),
                ]
            })
            .collect(),
        &[3, 4, 5],
    )
    .map_err(|_| INTERNAL)?;
    sheet(
        &mut w,
        "증빙 목록",
        &[
            "증빙 번호",
            "사용일",
            "전표 번호",
            "금액(원)",
            "원본 상태",
            "증빙철",
        ],
        r.receipts
            .iter()
            .map(|v| {
                vec![
                    v.number.clone(),
                    v.day.clone(),
                    v.seq.clone(),
                    v.amount.clone(),
                    if v.lost { "분실 승인" } else { "확인" }.into(),
                    v.binder.clone(),
                ]
            })
            .collect(),
        &[3],
    )
    .map_err(|_| INTERNAL)?;
    w.save_to_buffer().map_err(|_| INTERNAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_korean_titles_wrap_and_table_headers_repeat() -> AuthResult<()> {
        let mut p = Layout::new("학생회 결산서", "2026-12 · 출력 검사")?;
        let rows = (1..=120)
            .map(|n| {
                vec![
                    format!("제{n}호"),
                    "체육대회 응원 물품 / 재학생 간식과 행사 안내 현수막".repeat(2),
                    won("1000000000000001"),
                ]
            })
            .collect();
        p.table(
            &[72., 290., 149.],
            &["번호", "예산 항목", "기간 집행"],
            &[2],
            rows,
        );
        assert!(p.pages.len() >= 4);
        for page in p.pages.iter().chain([&p.page]) {
            assert!(page.y <= 778.);
            assert!(page.ink.iter().any(|l| l.text == "예산 항목"));
        }
        let bytes = p.finish()?;
        assert!(bytes.starts_with(b"%PDF-"));
        Ok(())
    }
}

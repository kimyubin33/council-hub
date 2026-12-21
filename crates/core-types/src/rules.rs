//! The desktop preview and the server validate exactly the same Markdown.
//! A span excludes the separator, so applying one motion preserves every
//! other article and all surrounding bytes (including CRLF).
use std::{collections::BTreeMap, ops::Range};
pub mod search;

pub const DRAFT: &str = include_str!("../../../규율.md");
pub const LIMIT: usize = 48 * 1024;
pub type Settings = BTreeMap<&'static str, i32>;

#[derive(Debug)]
pub struct Article<'a> {
    pub number: usize,
    pub title: &'a str,
    pub text: &'a str,
    pub raw: &'a str,
    pub key: String,
    span: Range<usize>,
}
#[derive(Debug)]
pub struct Chapter<'a> {
    pub part: &'static str,
    pub title: &'a str,
    pub articles: Vec<Article<'a>>,
}
#[derive(Debug)]
pub struct Book<'a> {
    pub source: &'a str,
    pub chapters: Vec<Chapter<'a>>,
    pub settings: Settings,
}
impl<'a> Book<'a> {
    pub fn articles(&self) -> impl Iterator<Item = &Article<'a>> {
        self.chapters
            .iter()
            .flat_map(|c| &c.articles)
            .filter(|a| a.number != 0)
    }
    pub fn find(&self, key: &str) -> Option<&Article<'a>> {
        self.articles().find(|a| a.key == key)
    }
    pub fn changes<'b>(&'b self, old: &Book<'_>) -> Vec<&'b Article<'a>> {
        self.articles()
            .filter(|a| {
                old.find(&a.key)
                    .is_none_or(|b| normalize(b.raw) != normalize(a.raw))
            })
            .collect()
    }
    pub fn replace(&self, key: &str, raw: &str) -> Result<String, String> {
        let item = self.find(key).ok_or("조항 번호를 확인하세요.")?;
        let mut next = self.source.to_owned();
        let mut text = raw.trim().to_string();
        if item.raw.contains("\r\n") && !text.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
        next.replace_range(item.span.clone(), &text);
        let new = parse(&next)?;
        if new.find(key).is_none_or(|a| a.raw != text) || new.changes(self).len() != 1 {
            return Err("조항 제목과 본문만 수정하세요. 번호와 순서는 유지해야 합니다.".into());
        }
        Ok(new.synced())
    }
    // Appendix 1 is derived from the voted text. Never take arbitrary edits
    // to a second article or to an appendix along with a motion.
    pub fn synced(&self) -> String {
        let mut s = self.source.to_string();
        for link in LINKS {
            let row = format!("| {} | ", link.row);
            if let Some((_, rest)) = s.rsplit_once(&row)
                && let Some(value) = rest.split('|').next()
                && let Some(cur) = number(value, link.column, link.unit)
            {
                let replacement = if link.unit == "원" {
                    money(self.settings[link.key])
                } else {
                    self.settings[link.key].to_string()
                };
                let updated = value.replacen(
                    &format!("{}{cur}{}", link.column, link.unit),
                    &format!("{}{replacement}{}", link.column, link.unit),
                    1,
                );
                s = s.replace(&format!("{row}{value}|"), &format!("{row}{updated}|"));
            }
        }
        s
    }
}
fn normalize(s: &str) -> String {
    s.replace("\r\n", "\n")
}
fn money(n: i32) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{},{:03}", money(n / 1000), n % 1000)
    }
}
pub struct Link {
    pub key: &'static str,
    pub article: usize,
    pub label: &'static str,
    prefix: &'static str,
    pub unit: &'static str,
    max: i32,
    row: &'static str,
    column: &'static str,
}
pub const LINKS: &[Link] = &[
    Link {
        key: "joint_won",
        article: 11,
        label: "공동 과제 금액",
        prefix: "예산 ",
        unit: "원",
        max: 999999999,
        row: "공동 과제 금액 기준",
        column: "",
    },
    Link {
        key: "opinion_hours",
        article: 12,
        label: "공동 과제 의견",
        prefix: "등록 후 ",
        unit: "시간",
        max: 720,
        row: "공동 과제 의견 기한",
        column: "",
    },
    Link {
        key: "report_hours",
        article: 19,
        label: "보고 결과 등록",
        prefix: "보고 후 ",
        unit: "시간",
        max: 720,
        row: "보고 결과 등록",
        column: "",
    },
    Link {
        key: "urgent_won",
        article: 24,
        label: "긴급 조치 한도",
        prefix: "한 번에 ",
        unit: "원",
        max: 999999999,
        row: "긴급 조치 금액 한도",
        column: "",
    },
    Link {
        key: "charter_days",
        article: 31,
        label: "헌장 개정 공고",
        prefix: "이유를 **",
        unit: "일",
        max: 90,
        row: "헌장 개정",
        column: "공고 ",
    },
    Link {
        key: "bylaw_days",
        article: 32,
        label: "세칙 개정 공고",
        prefix: "개정안을 **",
        unit: "일",
        max: 90,
        row: "세칙 개정",
        column: "공고 ",
    },
];
fn number<'a>(s: &'a str, prefix: &str, unit: &str) -> Option<&'a str> {
    let s = if prefix.is_empty() {
        s
    } else {
        s.split_once(prefix)?.1
    };
    let (digits, _) = s.split_once(unit)?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == ',')).then_some(digits)
}
fn digits(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect()
}
fn read_values(book: &Book<'_>) -> Result<Settings, String> {
    let mut values = Settings::new();
    for l in LINKS {
        let value=book.find(&format!("bylaw-{}",l.article)).and_then(|a|{
            if a.text.matches(l.prefix).count()!=1{return None;}
            let raw=number(a.text,l.prefix,l.unit)?;
            let n=raw.replace(',',"").parse::<i32>().ok()?;
            ((1..=l.max).contains(&n) && (raw==n.to_string()|| (l.unit=="원"&&raw==money(n)))).then_some(n)
        }).ok_or_else(||format!("세칙 제{}조 · {} 수치를 읽지 못했습니다. ‘{}숫자{}’ 형식으로 1~{} 사이의 값을 적으세요.",l.article,l.label,l.prefix,l.unit,l.max))?;
        values.insert(l.key, value);
    }
    Ok(values)
}

fn scan(source: &str) -> Result<Book<'_>, String> {
    let mut chapters: Vec<Chapter<'_>> = vec![];
    let mut part = "";
    let mut section = 0;
    let mut next = 1;
    let mut offset = 0;
    let mut active = false;
    let mut errors = vec![];
    for (i, line) in source.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += line.len();
        let s = line.trim_end();
        if s.starts_with("# ") {
            active = false;
            let (index, kind) = match s {
                "# 제1편 헌장" => (1, "헌장"),
                "# 제2편 세칙" => (2, "세칙"),
                "# 부칙" => (3, "부칙"),
                "# 부록" => (4, "부록"),
                _ if i == 0 => continue,
                _ => return Err(format!("{}행 · 편 제목을 확인하세요.", i + 1)),
            };
            if index != section + 1 {
                return Err(format!("{}행 · 편 순서를 확인하세요.", i + 1));
            }
            section = index;
            part = kind;
            next = 1;
            if section == 3 {
                chapters.push(Chapter {
                    part,
                    title: "시행과 첫 점검",
                    articles: vec![],
                });
            }
        } else if let Some(title) = s.strip_prefix("## ") {
            active = part == "부록";
            let articles = if active {
                vec![Article {
                    number: 0,
                    title,
                    text: "",
                    key: String::new(),
                    span: start..start + s.len(),
                    raw: s,
                }]
            } else {
                vec![]
            };
            chapters.push(Chapter {
                part,
                title,
                articles,
            });
        } else if s == "---" {
            active = false;
        } else if section != 0
            && (s.starts_with("**")
                || s.starts_with('#')
                || s.starts_with("세칙 제")
                || s.starts_with("부칙 제")
                || s.starts_with('제') && s.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        {
            let (prefix, slug) = match section {
                1 => ("제", "charter"),
                2 => ("세칙 제", "bylaw"),
                3 => ("부칙 제", "supplement"),
                _ => ("", ""),
            };
            let expected = format!("{prefix}{next}조");
            if let Some(c) = chapters
                .last_mut()
                .filter(|c| c.part == part && section <= 3)
                && let Some((title, body)) = s.strip_prefix("**").and_then(|t| t.split_once("**"))
                && let Some(rest) = title.strip_prefix(&expected)
                && ((rest.is_empty() && section == 3)
                    || (rest.starts_with(" (") && rest.ends_with(')') && rest.len() > 3))
                && title.chars().count() <= 90
            {
                c.articles.push(Article {
                    number: next,
                    title,
                    text: body,
                    raw: s,
                    span: start..start + s.len(),
                    key: format!("{slug}-{next}"),
                });
                next += 1;
                active = true;
            } else {
                errors.push(format!("{}행 · {expected} 제목 또는 번호", i + 1));
                if errors.len() >= 5 {
                    break;
                }
            }
        } else if active
            && !s.is_empty()
            && let Some(a) = chapters.last_mut().and_then(|c| c.articles.last_mut())
        {
            a.span.end = start + s.len();
            a.raw = &source[a.span.clone()];
            a.text = &a.raw[a.title.len() + if a.number == 0 { 3 } else { 4 }..];
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let mut book = Book {
        source,
        chapters,
        settings: Settings::new(),
    };
    if book.articles().count() != 55 || section != 4 {
        return Err("헌장 18조, 세칙 33조, 부칙 4조와 부록이 모두 필요합니다.".into());
    }
    for article in book.articles() {
        if article.text.trim().is_empty() || article.raw.chars().count() > 3000 {
            return Err(format!(
                "{} · 빈 본문이거나 3,000자를 넘었습니다.",
                article.title
            ));
        }
    }
    book.settings = read_values(&book)?;
    Ok(book)
}

fn skeleton(b: &Book<'_>) -> String {
    let mut s = String::new();
    let mut offset = 0;
    for a in b.articles() {
        s += &b.source[offset..a.span.start];
        s += &a.key;
        offset = a.span.end;
    }
    s += &b.source[offset..];
    normalize(&s)
}
pub fn parse(source: &str) -> Result<Book<'_>, String> {
    if source.len() > LIMIT || source.contains('\0') {
        return Err("UTF-8 Markdown 파일은 48 KiB까지 읽을 수 있습니다.".into());
    }
    let mut book = scan(source)?;
    let template = scan(DRAFT)?;
    if skeleton(&book) != skeleton(&template) {
        let values = std::mem::replace(&mut book.settings, template.settings.clone());
        if skeleton(&scan(&book.synced())?) != skeleton(&template) {
            return Err("편·장, 서문 또는 부록에 조항 밖의 변경이 있습니다. 내보낸 양식에서 조항만 수정하세요.".into());
        }
        book.settings = values;
    }
    // Do not silently adopt an unsupported numerical policy change.
    for item in book.articles().filter(|a| a.key.starts_with("bylaw-")) {
        let mut current = item.text.to_string();
        let mut original = template
            .find(&item.key)
            .ok_or("세칙 번호를 확인하세요.")?
            .text
            .to_string();
        for l in LINKS.iter().filter(|l| l.article == item.number) {
            for s in [&mut current, &mut original] {
                let n = number(s, l.prefix, l.unit).ok_or("연결 수치를 확인하세요.")?;
                *s = s.replacen(&format!("{}{n}{}", l.prefix, l.unit), l.prefix, 1);
            }
        }
        if digits(&current) != digits(&original) {
            return Err(format!(
                "{} · 아직 연동되지 않은 숫자 변경입니다. 기존 수치를 유지하세요.",
                item.title
            ));
        }
    }
    Ok(book)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_spans_and_mixed_edits() -> Result<(), String> {
        let windows = normalize(DRAFT).replace('\n', "\r\n");
        let b = parse(&windows)?;
        assert_eq!(b.articles().count(), 55);
        let changed = windows
            .replace("등록 후 48시간", "등록 후 36시간")
            .replace("(고르게 나눈다)", "(고르게 분담한다)");
        let new = parse(&changed)?;
        assert_eq!(new.changes(&b).len(), 2);
        let selected = new.find("bylaw-12").ok_or("missing")?;
        let one = b.replace(&selected.key, selected.raw)?;
        assert_eq!(
            one,
            windows
                .replace("등록 후 48시간", "등록 후 36시간")
                .replace("의견 기한 | 48시간", "의견 기한 | 36시간")
        );
        assert_eq!(parse(&one)?.settings["opinion_hours"], 36);
        Ok(())
    }
    #[test]
    fn invalid_import_is_never_partial() {
        for bad in [
            DRAFT.replace("세칙 제11조", "세칙 제10조"),
            DRAFT.replace("**제4조", "**제4"),
            DRAFT.replace("**3일 동안", "**0일 동안"),
            DRAFT.replace("## 제1장 목적", "## 제1장 변경"),
            DRAFT.replace("구성원 **7명", "구성원 **2명"),
            DRAFT.replace("등록 후 48시간", "등록 후 12,34시간"),
        ] {
            assert!(parse(&bad).is_err());
        }
    }
}

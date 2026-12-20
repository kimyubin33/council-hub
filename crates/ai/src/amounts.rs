//! The authenticated query supplies fields and amounts. A model may quote
//! an entire field on its own line. Unlinked money rejects the whole reply.
use core_types::{BudgetLineId, JournalEntryId};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Budget { id: BudgetLineId },
    Ledger { id: JournalEntryId },
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Sheet {
    pub source: Source,
    pub label: String,
    pub figures: Vec<Figure>,
}
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Figure {
    pub field: String,
    // Never round-trip accounting integers through a JS number.
    pub won: String,
}
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Text(String),
    Figure(usize),
}

impl Figure {
    pub fn new(field: &str, value: i128) -> Self {
        let raw = value.unsigned_abs().to_string();
        let mut won = String::new();
        if value < 0 {
            won.push('-');
        }
        for (i, d) in raw.chars().enumerate() {
            if i > 0 && (raw.len() - i).is_multiple_of(3) {
                won.push(',');
            }
            won.push(d);
        }
        won.push('원');
        Self {
            field: field.into(),
            won,
        }
    }
    fn matches(&self, amount: &str) -> bool {
        // No loose parsing of misplaced separators, extra signs or exponents.
        let Some(raw) = amount.strip_suffix('원') else {
            return false;
        };
        let raw = raw.trim_end();
        let expected = self.won.trim_end_matches('원');
        raw == expected || raw == expected.replace(',', "")
    }
}

impl Sheet {
    pub fn quotes(&self) -> String {
        self.figures
            .iter()
            .map(|v| format!("{}: {}", v.field, v.won))
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// Indices point into this exact sheet. Never use model-supplied links.
    pub fn check(&self, text: &str) -> Option<Vec<Part>> {
        let mut parts = Vec::new();
        let mut used = vec![false; self.figures.len()];
        let mut prose = String::new();
        for line in text.trim().lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some((field, value)) = line.split_once(':')
                && let Some(i) = self.figures.iter().position(|f| f.field == field.trim())
            {
                if used[i] || !self.figures[i].matches(value.trim()) {
                    return None;
                }
                used[i] = true;
                parts.push(Part::Figure(i));
            } else {
                // No numeric literals outside quotations in accounting replies.
                if line.nfkc().any(char::is_numeric) {
                    return None;
                }
                prose.push_str(line);
                parts.push(Part::Text(line.to_owned()));
            }
        }
        // Check text across line boundaries too, including split Korean units.
        (!parts.is_empty() && !mentions_amount(&prose)).then_some(parts)
    }
}

/// Ordinary chat, local model output and form advice have no linked amounts.
/// Keep common dates, room numbers and citation indices readable.
pub fn mentions_amount(s: &str) -> bool {
    let clean = s.nfkc().filter(|c| {
        !c.is_whitespace()
            && !c.is_control()
            && !matches!(c, '*' | '_' | '~' | '\u{60}'
            | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}')
    });
    let s: String = clean.map(|c| c.to_ascii_lowercase()).collect();
    if s.contains(['₩', '$', '€', '¥', '£', '￦'])
        || ["krw", "usd", "eur", "jpy", "cny"]
            .iter()
            .any(|k| s.contains(k))
    {
        return true;
    }
    for key in [
        "금액",
        "합계",
        "총액",
        "원화",
        "지출액",
        "잔액",
        "예산액",
        "단가",
        "집행액",
        "예약액",
        "수입액",
        "지출",
        "수입",
        "예산",
        "잔고",
        "비용",
        "가격",
        "결제액",
        "누계",
    ] {
        if s.match_indices(key).any(|(i, _)| {
            let tail = s[i + key.len()..].trim_start_matches(|c| ":=은는이가약총+-−()".contains(c));
            tail.starts_with(char::is_numeric)
                || tail
                    .chars()
                    .take_while(|c| "영일이삼사오육칠팔구십백천만억조".contains(*c))
                    .any(|c| "십백천만억조".contains(c))
        }) {
            return true;
        }
    }
    let mut prev = ' ';
    let mut comma = None;
    for (i, c) in s.char_indices() {
        let tail = &s[i..];
        let ordinary_word = ["원본", "원래", "원칙", "원인"]
            .iter()
            .any(|w| tail.starts_with(w));
        if (prev.is_numeric()
            || (!ordinary_word && "영일이삼사오육칠팔구십백천만억조".contains(prev)))
            && [
                "원", "달러", "유로", "엔화", "위안", "won", "圓", "円", "元",
            ]
            .iter()
            .any(|unit| s[i..].starts_with(unit))
        {
            return true;
        }
        if c == ',' && prev.is_numeric() {
            comma = Some(0);
        } else if c.is_numeric() {
            if let Some(n) = &mut comma {
                *n += 1;
                if *n == 3 {
                    return true;
                }
            }
        } else {
            comma = None;
        }
        prev = c;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_signed_won_and_field_required() {
        let sheet = Sheet {
            source: Source::Budget {
                id: BudgetLineId::generate(),
            },
            label: "행사".to_owned(),
            figures: vec![
                Figure::new("예산액", 100000),
                Figure::new("잔액", 83500),
                Figure::new("집행액", -3000),
            ],
        };
        assert_eq!(
            sheet.check("예산액: 100,000원\n잔액: 83500 원\n집행액: -3,000원\n확인하세요."),
            Some(vec![
                Part::Figure(0),
                Part::Figure(1),
                Part::Figure(2),
                Part::Text("확인하세요.".into())
            ])
        );
        assert_eq!(
            Figure::new("합계", 9007199254740993).won,
            "9,007,199,254,740,993원"
        );
        for bad in [
            "잔액: 100,000원",
            "잔액: 83,501원",
            "수입액: 83,500원",
            "잔액: 8,3500원",
            "잔액: 83500.0원",
            "잔액: 83,500원\n잔액: 83,500원",
            "집행액: 3,000원",
            "잔액: 83500원\n다른 지출 120원",
            "예산액: 100000원\n별도 오만\n원",
            "잔액: 83,500원\n나머지 500",
            "잔액: 83,500원 (약 8만원)",
            "₩83500",
            "잔액: ８３５００원",
            "",
        ] {
            assert!(sheet.check(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn unlinked_money_is_blocked() {
        for s in [
            "한도는 삼십만 원",
            "총액 -500",
            "잔액은 사십만",
            "수입액 (500)",
            "₩1",
            "３０００\u{200b}원",
            "KRW 7",
            "8,000",
            "50**원**",
            "1억 2천만원",
            "달러 5 USD",
            "십만원입니다",
            "-20.0원",
            "지출액 ３００",
        ] {
            assert!(mentions_amount(s), "{s}");
        }
        for s in [
            "2026년 8월 1일",
            "참가 인원 10명",
            "공원에서 모이세요. 이 원본은 보관하세요.",
            "[1] 회의실 203호",
            "다음 주에 확인하세요.",
        ] {
            assert!(!mentions_amount(s), "{s}");
        }
    }
}

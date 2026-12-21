//! Shared by the browser, the desktop model and the cloud citation picker.
use super::{Article, Book};
use std::collections::HashSet;

pub const NOT_FOUND: &str = "규율에서 해당 조항을 찾지 못했습니다";

/// Application questions should show text and let the user request interpretation.
pub fn needs_interpretation(question: &str) -> bool {
    let compact = question.split_whitespace().collect::<String>();
    [
        "해당",
        "이경우",
        "이상황",
        "우리경우",
        "이럴때",
        "가능",
        "허용",
        "위반",
        "해도",
        "해줘도",
        "해석",
        "적용",
        "되는지",
        "되나요",
        "될까",
        "괜찮",
        "판단",
        "맞나요",
        "맞는지",
        "적법",
        "예외로",
    ]
    .iter()
    .any(|w| compact.contains(w))
        || (["승인", "결재", "반려"].iter().any(|w| compact.contains(w))
            && ["누구", "누가", "권한", "몇명", "승인자", "결재자"]
                .iter()
                .any(|w| compact.contains(w)))
}

/// Rank (document/part, heading, original text) without modifying the originals.
pub fn rank(q: &str, articles: &[(&str, &str, &str)]) -> Vec<usize> {
    // A reference such as "세칙 제12조" must resolve to the heading itself.
    // Never substitute the charter's article 12 or a cross-reference in prose.
    let compact = q.split_whitespace().collect::<String>();
    let mut exact = HashSet::new();
    for (start, _) in compact.match_indices('제') {
        let Some((digits, _)) = compact[start + '제'.len_utf8()..].split_once('조') else {
            continue;
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let part = ["헌장", "세칙", "부칙"]
            .into_iter()
            .find(|part| compact[..start].ends_with(part));
        let label = format!("제{digits}조");
        let mut found = false;
        for (i, &(document, title, _)) in articles.iter().enumerate() {
            let heading = title
                .strip_prefix("세칙 ")
                .or_else(|| title.strip_prefix("부칙 "))
                .unwrap_or(title);
            if part.is_none_or(|p| document.ends_with(p)) && heading.starts_with(&label) {
                found = true;
                exact.insert(i);
            }
        }
        if !found {
            return vec![];
        }
    }
    let lower = q.to_lowercase();
    let terms = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| {
            let stem = [
                "에서는",
                "에서의",
                "으로는",
                "이라고",
                "에는",
                "에선",
                "에도",
                "대로",
                "으로",
                "에서",
                "까지",
                "이면",
                "인가요",
                "은",
                "는",
                "을",
                "를",
                "이",
                "가",
                "의",
                "에",
                "도",
                "와",
                "과",
            ]
            .iter()
            .find_map(|p| word.strip_suffix(p).filter(|s| s.chars().count() >= 2))
            .unwrap_or(word);
            (stem.chars().count() >= 2
                && ![
                    "규율",
                    "운영규율",
                    "조항",
                    "관련",
                    "대해서",
                    "알려줘",
                    "알려주세요",
                    "해야",
                    "하지",
                    "찾아줘",
                    "본문",
                    "원문",
                    "어디",
                    "어떤",
                    "어떻게",
                    "경우",
                    "알려",
                    "주세요",
                    "해당",
                    "규정",
                    "지침",
                    "학교",
                    "재정",
                    "회칙",
                    "해석",
                    "대한",
                    "대해",
                    "학칙",
                    "있는",
                    "있나요",
                    "합니다",
                    "하나요",
                ]
                .contains(&stem))
            .then_some(stem)
        })
        .collect::<HashSet<_>>();
    let unit = ["명", "일", "시간", "회", "번"]
        .into_iter()
        .find(|u| compact.contains(&format!("몇{u}")));
    let mut ranked = Vec::new();
    for (i, &(_, title, body)) in articles.iter().enumerate() {
        if !exact.is_empty() && !exact.contains(&i) {
            continue;
        }
        let title = title.to_lowercase().replace(' ', "");
        let body = body.to_lowercase().replace(' ', "");
        let mut score = i32::from(exact.contains(&i));
        for &word in &terms {
            if title.contains(word) {
                score += 6;
            } else if body.contains(word) {
                score += 1;
            }
        }
        if score > 0 && !body.is_empty() {
            // Prefer an explicit count over the general principle, but only
            // after matching the topic ("외부 보고는 몇 명이 해야 하지?").
            if unit.is_some_and(|u| {
                body.match_indices(u)
                    .any(|(i, _)| body[..i].ends_with(char::is_numeric))
            }) {
                score += 8;
            }
            ranked.push((score, i));
        }
    }
    ranked.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    ranked.into_iter().take(5).map(|(_, i)| i).collect()
}

pub fn candidates<'b, 's>(book: &'b Book<'s>, question: &str) -> Vec<&'b Article<'s>> {
    let all = book
        .chapters
        .iter()
        .flat_map(|c| {
            c.articles
                .iter()
                .filter(|a| a.number > 0)
                .map(|a| (c.part, a))
        })
        .collect::<Vec<_>>();
    let rows = all
        .iter()
        .map(|(part, a)| (*part, a.title, a.text))
        .collect::<Vec<_>>();
    let q = question.trim().to_owned();
    let mut words = q.split_whitespace();
    let query = match (words.next(), words.next(), words.next()) {
        (Some(part @ ("헌장" | "세칙" | "부칙")), Some(n), None) if n.parse::<usize>().is_ok() =>
        {
            format!("{part} 제{n}조")
        }
        _ => q,
    };
    rank(&query, &rows).into_iter().map(|i| all[i].1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{DRAFT, parse};
    #[test]
    fn question_search_limits_candidates_and_disambiguates_parts() -> Result<(), String> {
        let book = parse(DRAFT)?;
        for q in [
            "외부 보고는 몇 명이 해야 하지?",
            "규율에서 외부 보고는 몇 명이 하지?",
        ] {
            let rows = candidates(&book, q);
            assert!(rows.len() <= 5 && rows.first().is_some_and(|a| a.key == "bylaw-19"));
            assert!(rows.iter().all(|a| a.number > 0));
        }
        for (q, k) in [
            ("세칙 12", "bylaw-12"),
            ("규율 헌장 제12조", "charter-12"),
            ("부칙 제 1 조", "supplement-1"),
        ] {
            let rows = candidates(&book, q);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].key, k);
        }
        for q in [
            "규율에서 없는단어xyz",
            "세칙 제999조 외부 보고",
            "헌장 제29조",
            "규율",
            "",
        ] {
            assert!(candidates(&book, q).is_empty());
        }
        assert!(needs_interpretation("이 경우도 긴급 조치에 해당하나요?"));
        assert!(needs_interpretation("누가 결재해야 하나요?"));
        assert!(!needs_interpretation("외부 보고는 몇 명이 해야 하지?"));
        Ok(())
    }
}

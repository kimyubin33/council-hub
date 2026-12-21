//! Navigation always uses the effective edition. A bundled draft is only
//! available as a reading copy before adoption.
use crate::{
    meeting::{esc, raw, rows},
    view::plain,
};
use core_types::rules::{Book, DRAFT, LINKS, parse};
use serde_json::Value;
pub mod lookup;
pub fn source(d: &Value) -> &str {
    d["source"].as_str().unwrap_or(DRAFT)
}
pub fn edition(d: &Value) -> u64 {
    d["edition"].as_u64().unwrap_or_default()
}
pub fn side(d: &Value, selected: usize) -> String {
    let mut s = String::from("<h2>학생회 운영 규율</h2>");
    let mut last = "";
    if let Ok(b) = parse(source(d)) {
        for (i, c) in b.chapters.iter().enumerate() {
            if last != c.part {
                last = c.part;
                s += &format!("<h3>{last}</h3>");
            }
            s += &format!(
                r#"<button class="ru-part" id="ru-part-{i}" aria-pressed="{}">{}</button>"#,
                i == selected,
                plain(c.title)
            );
        }
    }
    s
}
pub fn bylaw(n: usize) -> Option<usize> {
    parse(DRAFT)
        .ok()?
        .chapters
        .iter()
        .position(|c| c.part == "세칙" && c.articles.iter().any(|a| a.number == n))
}
pub fn panel(d: &Value) -> String {
    let mut s = if edition(d) == 0 {
        "<p>의결 전 초안입니다. 제정 표결에서 학회장과 부학회장을 포함해 8명 이상 찬성하면 시행됩니다.</p>".into()
    } else {
        format!(
            "<p>제{}판 · {} 시행</p><details><summary>원문 SHA-256</summary><p class=\"ru-hash\">{}</p></details>",
            edition(d),
            esc(&d["effective"]),
            esc(&d["hash"])
        )
    };
    s += "<p>검색창에 조항 링크나 ‘세칙 6’처럼 번호를 입력하세요.</p>";
    if let Ok(b) = parse(source(d)) {
        s += "<h3>세칙과 연결된 설정</h3>";
        for l in LINKS {
            s += &format!(
                r#"<button class="ru-setting" id="hb-rule-{}-settings"><span>{}</span><b>{}{}</b></button>"#,
                l.article, l.label, b.settings[l.key], l.unit
            );
        }
    }
    s
}
pub fn page(d: &Value, selected: usize) -> String {
    let status = if edition(d) == 0 {
        "v0.1 초안 · 의결 전".to_string()
    } else {
        format!("제{}판 · 시행 중", edition(d))
    };
    let tools = if d["write"] == true {
        r#"<button id="ru-interpret">규정 해석 묻기</button><button id="ru-history">발의·이력</button><button id="ru-import">가져오기</button>"#
    } else {
        ""
    };
    let tip = if cfg!(feature = "mobile") {
        "관련 조항을 최대 5개까지 원문으로 보여 줍니다."
    } else {
        "이 PC의 자체 AI로 요약합니다. 모델이 없으면 관련 조항만 표시합니다."
    };
    format!(
        r#"<div class="hb-head ru-head"><div><span class="tag gold">{status}</span><h1>학생회 운영 규율</h1></div><div class="ru-actions">{tools}<button id="ru-export">원문 내보내기 .md</button></div></div>
    <div class="ru-filter field">{}<input type="search" id="ru-q" placeholder="전체 조항에서 검색 · 넘김 요청, 세칙 6" maxlength="120" aria-label="규율 검색"></div>
    <div class="ru-lookup">
      <div class="ru-ask-line"><label for="ru-ask">규율에 질문</label><input id="ru-ask" maxlength="650" autocomplete="off" placeholder="외부 보고는 몇 명이 해야 하나요?"><button class="primary" id="ru-find">조항 찾기</button><button id="ru-find-stop" hidden>중단</button></div>
      <small id="ru-ask-tip">{tip}</small>
      <div id="ru-answer" role="status"></div>
    </div>
    <div id="ru-body">{}</div>"#,
        crate::view::icon("search"),
        content(d, selected, "")
    )
}
pub fn content(d: &Value, selected: usize, query: &str) -> String {
    let q = query.trim().to_lowercase();
    let mut html = String::new();
    let mut count = 0;
    let Ok(b) = parse(source(d)) else {
        return "원문을 읽지 못했습니다. 다시 불러오세요.".into();
    };
    for (i, c) in b.chapters.iter().enumerate() {
        if q.is_empty() && i != selected {
            continue;
        }
        let mut header = false;
        for a in &c.articles {
            if !q.is_empty() {
                let key = format!("{} {}", c.part, a.number);
                let text = format!("{} {} {} {}", c.part, c.title, a.title, a.text).to_lowercase();
                if q != key
                    && q != format!("rules://{}", a.key)
                    && !q.split_whitespace().all(|w| text.contains(w))
                {
                    continue;
                }
            }
            if !header {
                html += &format!("<h2>{} · {}</h2>", c.part, plain(c.title));
                header = true;
            }
            count += 1;
            html += &format!(
                r#"<article id="ru-{i}-{}" class="glass card ru-article"><h3>{}{}</h3>{}"#,
                a.number,
                if c.part == "헌장" { "헌장 · " } else { "" },
                plain(a.title),
                crate::reviews::markdown_table(a.text.trim())
            );
            if a.number != 0 {
                let key = &a.key;
                html += &format!(
                    r#"<footer class="ru-actions"><button id="ru-copy-{key}">링크 복사</button><button id="ru-uses-{key}">이 조항이 쓰이는 곳</button>"#
                );
                if d["write"] == true && edition(d) > 0 {
                    html += &format!(r#"<button id="ru-edit-{key}">개정 발의</button>"#);
                }
                html += "</footer>";
            } else if a.title.contains("개정 이력") && d["write"] == true {
                html += r#"<p>위 표는 가져온 파일에 들어 있는 내용입니다. 의결한 날짜와 표결 결과는 발의·이력에서 확인하세요.</p><button id="ru-log">발의·이력 보기</button>"#;
            }
            html += "</article>";
        }
    }
    if !q.is_empty() {
        format!(r#"<p role="status">검색 결과 {count}건</p>{html}"#)
    } else {
        html
    }
}
pub fn uses(book: &Book<'_>, key: &str) -> String {
    let Some(a) = book.find(key) else {
        return String::new();
    };
    let area = if key.starts_with("bylaw-") {
        match a.number {
            1..=3 => "구성원과 부서 · 권한 관리",
            4..=10 => "할 일 · 업무 분담과 넘김",
            11..=12 => "공동 과제 · 지출 품의",
            13..=18 => "회의 · 주간 점검과 회의록",
            19..=21 => "외부 보고 · 결과 확인",
            22..=23 => "결재함 · 대행",
            24..=25 => "지출 · 증빙과 이해관계",
            26..=27 => "결정 · 긴급 조치와 재논의",
            28..=30 => "공식 기록 · 인수인계",
            _ => "규율 · 발의와 표결",
        }
    } else if key.starts_with("supplement-") {
        "규율 · 제정과 시행"
    } else {
        match a.number {
            1..=7 => "구성원 · 부서와 권한",
            8..=10 => "할 일 · 공동 과제",
            11..=13 => "회의 · 결정과 재논의",
            14..=15 => "장부 · 외부 보고",
            _ => "규율 · 개정 절차",
        }
    };
    let mut s = format!("<h3>{}</h3><p>{area}</p>", plain(a.title));
    for l in LINKS
        .iter()
        .filter(|l| key == format!("bylaw-{}", l.article))
    {
        s += &format!(
            "<p>{} · <b>{}{}</b></p>",
            l.label, book.settings[l.key], l.unit
        );
    }
    s
}

pub fn compare(before: &str, after: &str) -> String {
    // Mark only differing characters. Keep Markdown literally visible,
    // and compute byte offsets only at UTF-8 character boundaries.
    fn marked(s: &str, other: &str) -> String {
        let start: usize = s
            .chars()
            .zip(other.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        let suffix: usize = s[start..]
            .chars()
            .rev()
            .zip(other[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        let end = s.len() - suffix;
        if end == start {
            return plain(s);
        }
        format!(
            "{}<mark>{}</mark>{}",
            plain(&s[..start]),
            plain(&s[start..end]),
            plain(&s[end..])
        )
    }
    let before = before.replace("\r\n", "\n");
    let after = after.replace("\r\n", "\n");
    format!(
        r#"<div class="ru-diff"><div><h3>이전</h3><pre>{}</pre></div><div><h3>개정안</h3><pre>{}</pre></div></div>"#,
        marked(&before, &after),
        marked(&after, &before)
    )
}
fn settings_delta(old: &Book<'_>, new: &Book<'_>, key: &str) -> String {
    LINKS
        .iter()
        .filter(|l| {
            (key == "adopt" || key == format!("bylaw-{}", l.article))
                && old.settings[l.key] != new.settings[l.key]
        })
        .map(|l| {
            format!(
                r#"<p class="ru-change">설정 변경 · {}　{} → {}{} · 부록 1에도 반영</p>"#,
                l.label, old.settings[l.key], new.settings[l.key], l.unit
            )
        })
        .collect()
}
pub fn preview(d: &Value, source_text: &str) -> Result<String, String> {
    let b = parse(source_text)?;
    let old = parse(source(d))?;
    let mut s = String::from(
        r#"<div class="ru-summary"><b>55개 조항</b><span>헌장 18 · 세칙 33 · 부칙 4</span><span>읽지 못한 부분 0건</span></div><details><summary>조항 목록 펼치기</summary>"#,
    );
    for c in &b.chapters {
        if c.part == "부록" {
            continue;
        }
        s += &format!("<h3>{} · {}</h3>", c.part, plain(c.title));
        for a in &c.articles {
            s += &format!("<div>{}</div>", plain(a.title));
        }
    }
    s += "</details>";
    let changes = b.changes(&old);
    if edition(d) == 0 {
        if b.synced() != source_text {
            return Err("부록 1과 세칙 수치가 다릅니다. 두 곳을 일치시켜 주세요.".into());
        }
        s += &format!(
            r#"<p>초안과 다른 조항 {}개 · 전체 광장 회의에서 학회장단 두 명을 포함해 8명 이상 찬성하면 제1판으로 시행합니다.</p><details><summary>제정 원문 전체 보기</summary><pre>{}</pre></details>{}"#,
            changes.len(),
            plain(source_text),
            settings_delta(&old, &b, "adopt")
        );
    } else if changes.is_empty() {
        return Err("현재 판과 다른 조항이 없습니다.".into());
    } else {
        s += &format!(
            "<p>변경된 {}개 조항을 각각 확인하고 하나씩 발의하세요.</p>",
            changes.len()
        );
    }
    for a in changes {
        let Some(before) = old.find(&a.key) else {
            return Err("조항 번호를 확인하세요.".into());
        };
        let mut button = String::new();
        if edition(d) > 0 {
            button = settings_delta(&old, &b, &a.key);
            button += &format!(
                r#"<button id="ru-pick-{}">이 조항 발의 준비</button>"#,
                a.key
            );
        }
        s += &format!(
            r#"<details open><summary>{}</summary>{}{button}</details>"#,
            plain(a.title),
            compare(before.raw, a.raw)
        );
    }
    if edition(d) == 0 {
        s += &submit("제정안 올리기");
    }
    Ok(s)
}
fn submit(label: &str) -> String {
    format!(
        r#"<label>제안 이유<input id="ru-reason" maxlength="500" placeholder="구성원에게 공개할 이유를 적어 주세요"></label><button id="ru-submit" class="primary">{label}</button>"#
    )
}
pub fn confirm(b: &Book<'_>, key: &str, raw: &str) -> Result<String, String> {
    let next = b.replace(key, raw)?;
    let new = parse(&next)?;
    let old = b.find(key).ok_or("조항이 없습니다.")?;
    let process = if key.starts_with("bylaw-") {
        format!(
            "{}일 공고 후 회의에서 6명 이상 찬성하면 즉시 시행합니다.",
            b.settings["bylaw_days"]
        )
    } else {
        format!(
            "학회장단 두 명 또는 부장 네 명이 공동 발의합니다. {}일 공고 후 기명 표결에서 학회장단을 포함해 8명 이상 찬성하면 다음 날 시행합니다.",
            b.settings["charter_days"]
        )
    };
    Ok(format!(
        "<p>{process}</p>{}{}{}",
        compare(old.raw, raw),
        settings_delta(b, &new, key),
        submit("개정안 발의")
    ))
}
pub fn history(d: &Value) -> String {
    let mut s =
        String::from(r#"<div class="ru-actions"><button id="ru-refresh">새로고침</button></div>"#);
    if rows(&d["items"]).is_empty() {
        s += "<p>아직 발의된 안건이 없습니다.</p>";
    }
    for (i, p) in rows(&d["items"]).iter().enumerate() {
        let state = match raw(&p["status"]) {
            "sign" => "공동 발의 서명 중",
            "notice" => "전체 광장 공고 중",
            "ready" => "다음 전체 광장 회의 대기",
            "meeting" => "회의 상정",
            "scheduled" => "가결 · 시행 예정",
            "passed" => "가결",
            "withdrawn" => "철회",
            _ => "부결",
        };
        let version = p["edition"]
            .as_u64()
            .map_or(String::new(), |v| format!("제{v}판 · "));
        s += &format!(
            r#"<details {}><summary><span class="tag gold">{version}{state}</span> {}</summary><p>{} · {} 발의　{}</p><small>서명 · {}</small>"#,
            if i == 0 { "open" } else { "" },
            esc(&p["title"]),
            esc(&p["created"]),
            esc(&p["author"]),
            esc(&p["reason"]),
            esc(&p["signers"])
        );
        if p["status"] == "sign" {
            s +=
                "<p>학회장과 부학회장이 모두 서명하거나 부장 4명이 서명하면 공고를 시작합니다.</p>";
        }
        if p["article"] != "adopt" && p["ready"].is_string() {
            s += &format!(
                "<p>공고 · {} ~ {}</p>",
                esc(&p["published"]),
                esc(&p["ready"])
            );
        }
        if p["counts"].is_array() {
            let c = &p["counts"];
            s += &format!(
                "<p>{} · 찬성 {} · 반대 {} · 기권 {}</p><small>{}</small>",
                esc(&p["decided"]),
                c[0],
                c[1],
                c[2],
                esc(&p["names"])
            );
        }
        if p["hash"].is_string() {
            s += &format!(
                r#"<p>시행 · {}</p><small class="ru-hash">SHA-256　{}</small>"#,
                esc(&p["effective"]),
                esc(&p["hash"])
            );
        }
        for change in rows(&p["changes"]) {
            s += &format!("<p class=\"ru-change\">설정 변경 · {}</p>", esc(change));
        }
        if p["article"] == "adopt" {
            s += &format!(
                "<details><summary>제정 원문 보기</summary><pre>{}</pre></details>",
                esc(&p["proposed"])
            );
        } else {
            s += &compare(raw(&p["previous"]), raw(&p["proposed"]));
        }
        if p["sign"] == true {
            s += &format!(
                r#"<button id="ru-sign-{}">공동 발의 서명</button>"#,
                esc(&p["id"])
            );
        }
        if p["withdraw"] == true {
            s += &format!(
                r#"<button id="ru-withdraw-{}">발의 철회</button>"#,
                esc(&p["id"])
            );
        }
        s += "</details>";
    }
    s
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn highlights_korean_and_escapes_only_after_comparing() {
        let diff = compare("한글 48시간\r\n기한", "한글 36시간\n기한");
        assert!(diff.contains("<mark>48</mark>") && diff.contains("<mark>36</mark>"));
        assert!(compare("가나", "가<b>나").contains("가<mark>&lt;b&gt;</mark>나"));
    }
    #[test]
    fn draft_has_complete_sections_and_stable_bylaw_links() {
        let d = json!({"edition":0,"write":true});
        for n in 1..=33 {
            let Some(i) = bylaw(n) else { unreachable!() };
            assert!(content(&d, i, "").contains(&format!("ru-{i}-{n}\"")));
        }
        assert!(side(&d, 0).contains("개정 이력"));
        assert!(page(&d, 0).contains("의결 전"));
        assert!(content(&d, 0, "세칙 6").contains("분담 점검"));
        assert!(content(&d, 0, "넘김 요청").contains("부담당자"));
        assert!(content(&d, 0, "세칙 8").contains("<table>"));
        assert!(content(&d, 0, "<img>").contains("검색 결과 0건"));
        assert!(content(&d, 0, "rules://bylaw-8").contains("검색 결과 1건"));
        assert!(!page(&d, 0).contains("ru-edit-"));
        assert!(!page(&Value::Null, 0).contains("ru-import"));
    }
    #[test]
    fn preview_and_history_are_escaped_and_isolate_each_article() -> Result<(), String> {
        let mut d = json!({"edition":0,"write":true,"source":DRAFT});
        assert!(preview(&d, DRAFT)?.contains("제정안 올리기"));
        d["edition"] = json!(4);
        let source = DRAFT
            .replace("등록 후 48시간", "등록 후 60시간")
            .replace("제1조 (목적)", "제1조 (<i>목적)");
        let p = preview(&d, &source)?;
        assert_eq!(p.matches("이 조항 발의 준비").count(), 2);
        assert!(p.contains("48 → 60시간") && !p.contains("<i>"));
        assert!(preview(&d, DRAFT).is_err());
        let b = parse(DRAFT)?;
        assert!(uses(&b, "bylaw-12").contains("48시간"));
        let item = parse(&source)?.find("bylaw-12").ok_or("missing")?.raw;
        assert!(confirm(&b, "bylaw-12", item)?.contains("3일 공고"));
        let history = history(
            &json!({"items":[{"title":"<script>","status":"notice","proposed":"<img>","previous":"이전"}]}),
        );
        assert!(
            history.contains("공고 중")
                && !history.contains("<script>")
                && !history.contains("<img>")
        );
        Ok(())
    }
}

//! Render only explicitly selected, escaped data. No HTML, URLs or actions
//! supplied by the model are interpreted as document links.
use crate::view::{icon, plain};
use serde_json::Value;

pub fn name(provider: &str) -> &'static str {
    match provider {
        "openai" => "ChatGPT",
        "anthropic" => "Claude",
        "google" => "Gemini",
        #[cfg(not(feature = "mobile"))]
        "ollama" => "자체 AI",
        _ => "AI",
    }
}
fn raw(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

pub fn shell(
    page: usize,
    tab: usize,
    rooms: &[(String, String)],
    room: Option<&str>,
    demo: bool,
) -> String {
    let mut options = String::from(r#"<option value="">방 자료 없이 질문</option>"#);
    for (id, label) in rooms {
        options += &format!(
            r#"<option value="{}" {}>{}</option>"#,
            plain(id),
            if Some(id.as_str()) == room {
                "selected"
            } else {
                ""
            },
            plain(label)
        );
    }
    let close = if page == 5 {
        String::new()
    } else {
        format!(
            r#"<button class="icon" id="ai-close" title="닫기" aria-label="도우미 닫기">{}</button>"#,
            icon("close")
        )
    };
    let tools = match page {
        1 if cfg!(feature = "mobile") => r#"<button id="ai-review">사전 점검</button>"#,
        7 if cfg!(feature = "mobile") => r#"<button id="ai-review">본문 검토</button>"#,
        5 if cfg!(feature = "mobile") => r#"<button id="ai-interpret">규정 해석</button>"#,
        1 => {
            r#"<button id="ai-review">사전 점검</button><button id="ai-proof">문장 다듬기</button>"#
        }
        7 => {
            r#"<button id="ai-review">본문 검토</button><button id="ai-proof">문장 다듬기</button>"#
        }
        4 => r#"<button id="ai-budget">이 항목 설명</button>"#,
        2 if tab == 0 && !cfg!(feature = "mobile") => {
            r#"<button id="ai-summary">대화 요약</button>"#
        }
        5 => {
            r#"<button id="ai-summary">대화 요약</button><button id="ai-proof">문장 다듬기</button><button id="ai-interpret">규정 해석</button>"#
        }
        6 => r#"<button id="ai-interpret">규정 해석</button>"#,
        _ => "",
    };
    let personal = if demo {
        ""
    } else {
        r#"<button id="hb-personal">내 설정</button>"#
    };
    #[cfg(feature = "mobile")]
    let setup = "";
    #[cfg(not(feature = "mobile"))]
    let setup = crate::local_ai::OPEN;
    let quick = if cfg!(feature = "mobile") {
        ""
    } else {
        r#"<button id="ai-quick" class="la-desktop" aria-pressed="false">빠른 답 · 자체 AI</button>"#
    };
    let mut html = format!(
        r#"<section class="glass ai-card">
    <header><h2>{} AI 도우미</h2><button id="ai-clear">대화 지우기</button><button id="ai-refresh" class="icon" aria-label="사용량과 모델 새로고침" title="새로고침">{}</button>{close}</header>
    <div class="ai-notice">AI 의견은 참고용입니다. 승인과 금액은 사람이 확인합니다.</div>
    <div class="ai-options"><select id="ai-room" aria-label="참고할 방" {}>{options}</select>
    <div class="ai-row"><select id="ai-provider" aria-label="클라우드 모델"><option value="">모델 확인 중</option></select>
    {quick}</div></div>
    <div id="ai-meter"></div><div id="ai-history" role="log" aria-label="이 화면의 대화"></div>
    <div id="ai-bottom"><div class="ai-links">{}{personal}</div>
    <div id="ai-tools">{tools}<button id="ai-find">규율 찾기</button><button id="ai-cancel-tool" hidden>선택 해제</button></div>
    <div id="ai-route"></div><div id="ai-status" role="status"></div>
    <div class="ai-compose"><textarea id="ai-question" aria-label="질문" rows="2" maxlength="650" placeholder="질문을 입력하세요" ></textarea>
    <button id="ai-send" class="primary" title="Ctrl+Enter로 보내기">보내기</button>
    <button id="ai-stop" hidden>중단</button></div></div></section>"#,
        icon("ai"),
        icon("refresh"),
        if page == 2 || demo { "disabled" } else { "" },
        setup
    );
    if demo {
        html = html
            .replace("모델 확인 중", "체험 모드")
            .replace("질문을 입력하세요", "로그인 후 질문할 수 있습니다");
    }
    html
}

pub fn meter(usage: &Value) -> String {
    if usage["enabled"] != true {
        return "<small>현재 사용할 수 있는 클라우드 모델이 없습니다.</small>".into();
    }
    let mut s = format!(
        "<small>{} 클라우드 사용량 · 사용 중인 요청 포함</small>",
        plain(raw(&usage["month"]))
    );
    for (key, label) in [("personal", "나"), ("organisation", "전체")] {
        let m = &usage[key];
        let cap = m["limit_won"].as_u64().unwrap_or_default();
        let used = m["spent_won"]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(m["held_won"].as_u64().unwrap_or_default());
        let percent = used
            .saturating_mul(100)
            .checked_div(cap)
            .unwrap_or(100)
            .min(100);
        s += &format!(
            r#"<div class="ai-bar"><span>{label}</span><progress aria-label="{label} 사용률" max="100" value="{percent}"></progress><span>{used} / {cap}원</span></div>"#
        );
    }
    s
}

pub fn original(sheet: &Value, selected: usize, changed: bool) -> String {
    let mut html = format!(
        r#"<section class="ai-original"><h3>{}</h3><p>{}</p><dl>"#,
        plain(raw(&sheet["label"])),
        if changed {
            "이전 답변과 달라진 최신 회계 자료입니다."
        } else {
            "현재 원본과 답변의 금액이 일치합니다."
        }
    );
    for (i, row) in sheet["figures"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        html += &format!(
            r#"<div class="{}"><dt>{}</dt><dd>{}</dd></div>"#,
            if i == selected { "chosen" } else { "" },
            plain(raw(&row["field"])),
            plain(raw(&row["won"]))
        );
    }
    html + "</dl></section>"
}

fn content(index: usize, r: &Value) -> Option<String> {
    if r["sheet"].is_null() {
        return Some(format!("<p>{}</p>", plain(raw(&r["text"]))));
    }
    let sheet = &r["sheet"];
    let mut html = format!(
        r#"<small class="ai-ref">{}</small>"#,
        plain(sheet["label"].as_str()?)
    );
    for part in r["parts"].as_array()? {
        if let Some(s) = part["text"].as_str() {
            html += &format!("<p>{}</p>", plain(s));
        } else {
            let i = usize::try_from(part["figure"].as_u64()?).ok()?;
            let row = sheet["figures"].get(i)?;
            html += &format!(
                r#"<button class="ai-amount" id="ai-figure-{index}-{i}" title="최신 회계 원본 확인"><span>{}</span><strong>{}</strong>{}</button>"#,
                plain(row["field"].as_str()?),
                plain(row["won"].as_str()?),
                icon("chevron")
            );
        }
    }
    Some(html)
}

pub fn message(index: usize, q: &str, reply: &Value) -> String {
    if reply["lookup"] == true {
        return format!(
            r#"<article><div class="ai-me">{}</div><div class="ai-answer">{}</div></article>"#,
            plain(q),
            crate::rules::lookup::render(reply, Some(index))
        );
    }
    let provider = name(raw(&reply["provider"]));
    let mut s = format!(
        r#"<article><div class="ai-me">{}</div><div class="ai-answer"><b>{provider} · {}</b>{}"#,
        plain(q),
        plain(raw(&reply["model"])),
        content(index, reply)
            .unwrap_or_else(|| "<p>금액 확인에 실패해 답변을 표시하지 않았습니다.</p>".into())
    );
    if let Some(rows) = reply["citations"].as_array().filter(|s| !s.is_empty()) {
        s += &format!(
            r#"<section class="ai-citations"><b>근거 조항 {}개</b>"#,
            rows.len()
        );
        for row in rows {
            s += &format!(
                r#"<details><summary><small>{}</small>{}</summary><div class="ai-original-rule">{}</div></details>"#,
                plain(raw(&row["document"])),
                plain(raw(&row["title"])),
                crate::reviews::markdown_table(raw(&row["body"]))
            );
        }
        s += "<small>AI 해석과 원문이 다르면 원문을 따르세요. 의결 전 초안은 참고용입니다.</small></section>";
    }
    if let Some(rows) = reply["sources"].as_array().filter(|s| !s.is_empty()) {
        s += &format!("<details><summary>참고 자료 {}개</summary>", rows.len());
        for (i, row) in rows.iter().enumerate() {
            let label = match raw(&row["kind"]) {
                "record" => "공식 기록",
                "file" => "파일",
                "chat" => "대화",
                _ => continue,
            };
            s += &format!(
                r#"<button id="ai-source-{index}-{i}">[{}] {label} · {}</button>"#,
                i + 1,
                plain(raw(&row["title"]))
            );
        }
        s += "</details>";
    }
    s + "</div></article>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn citations_render_original_text_without_interpreting_markup() {
        let reply = json!({"text":"절차 확인","citations":[{"document":"의결 전 초안","title":"제12조 (긴급 조치)","body":"<script>링크</script>"}]});
        let html = message(0, "질문", &reply);
        assert!(
            html.contains("제12조")
                && html.contains("&lt;script&gt;")
                && !html.contains("<script>")
        );
        assert!(shell(6, 0, &[], None, false).contains("ai-interpret"));
    }
    #[test]
    fn money_uses_db_fields_and_ignores_raw_text_and_links() {
        let mut r = json!({"provider":"google","model":"예시","text":"1,000원",
            "sheet":{"label":"기획부 <script>","figures":[{"field":"잔액","won":"99,000원"}]},
            "parts":[{"figure":0},{"text":"<img>"}]});
        let h = message(1, "잔액", &r);
        assert!(h.contains("ai-figure-1-0") && h.contains("99,000원") && h.contains("&lt;img&gt;"));
        assert!(!h.contains("1,000원") && !h.contains("<script>"));
        let view = original(&r["sheet"], 0, true);
        assert!(view.contains("chosen") && view.contains("최신") && !view.contains("<script>"));
        r["parts"][1] = json!({"figure":5});
        let blocked = message(1, "잔액", &r);
        assert!(blocked.contains("금액 확인에 실패") && !blocked.contains("99,000원"));
    }
    #[test]
    fn sources_and_model_output_are_text_only() {
        let reply = json!({"provider":"google","model":"<svg>","text":"[1] <img onerror=bad>","sources":[{"kind":"record","title":"<script>"},{"kind":"url","title":"javascript:bad"}]});
        let html = message(2, "<iframe>", &reply);
        assert!(
            html.contains("ai-source-2-0") && html.contains("Gemini") && html.contains("&lt;img")
        );
        assert!(
            !html.contains("<img") && !html.contains("<script") && !html.contains("javascript:")
        );
    }
    #[test]
    fn panel_includes_held_spend_and_contextual_tools() {
        let s = meter(
            &json!({"enabled":true,"month":"2026-12","personal":{"limit_won":100,"held_won":10,"spent_won":70}}),
        );
        assert!(s.contains("80 / 100원") && s.contains("value=\"80\""));
        let room = shell(2, 0, &[("one".into(), "<기획>".into())], Some("one"), false);
        assert!(
            room.contains("selected>&lt;기획&gt;")
                && room.contains("ai-summary") != cfg!(feature = "mobile")
                && !room.contains("ai-review")
        );
        assert_ne!(
            shell(1, 0, &[], None, false).contains("ai-proof"),
            cfg!(feature = "mobile")
        );
        if cfg!(feature = "mobile") {
            let panel = shell(5, 0, &[], None, false);
            assert!(panel.contains("ai-find") && panel.contains("ai-interpret"));
            for id in ["ai-quick", "ai-summary", "ai-proof", "la-expand", "la-open"] {
                assert!(!panel.contains(id));
            }
        }
        assert!(shell(4, 0, &[], None, false).contains("ai-budget"));
        assert!(shell(5, 0, &[], None, true).contains("로그인 후"));
    }
}

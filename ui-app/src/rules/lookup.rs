//! Resolve the trusted key against the copy on screen. No model-provided
//! heading, original text, action or link is used when rendering.
use super::*;
use core_types::rules::search;
use serde_json::json;

const STALE: &str = "규율을 다시 불러온 뒤 질문하세요.";

pub fn answer(d: &Value, q: &str, model: Option<&Value>) -> Result<Value, &'static str> {
    let version = d["edition"].as_u64().ok_or(STALE)?;
    if version > 0 && !d["source"].is_string() {
        return Err(STALE);
    }
    let b = parse(source(d)).map_err(|_| STALE)?;
    let mut rows = search::candidates(&b, q);
    let mut s =
        json!({"lookup":true,"edition":version,"interpret":search::needs_interpretation(q)});
    if let Some(m) = model {
        if m["edition"] != version {
            return Err(STALE);
        }
        let summary = m["summary"].as_str().unwrap_or_default().trim();
        if m["provider"] != "ollama"
            || summary.is_empty()
            || summary.chars().count() > 140
            || summary.chars().any(char::is_control)
            || s["interpret"] == true
        {
            return Err(search::NOT_FOUND);
        }
        rows.retain(|a| m["key"] == a.key);
        s["summary"] = json!(summary);
        s["model"] = m["model"].clone();
    }
    if rows.is_empty() {
        return Err(search::NOT_FOUND);
    }
    s["articles"] = json!(
        rows.iter()
            .map(|a| {
                let prefix = if a.key.starts_with("charter-") {
                    "헌장 · "
                } else {
                    ""
                };
                json!({"key":a.key,"title":format!("{prefix}{}",a.title),"body":a.text.trim()})
            })
            .collect::<Vec<_>>()
    );
    Ok(s)
}

pub fn render(s: &Value, turn: Option<usize>) -> String {
    let version = match s["edition"].as_u64().unwrap_or(0) {
        0 => "의결 전 초안".to_owned(),
        n => format!("제{n}판 시행 중"),
    };
    let mut html = String::from(r#"<section class="ru-matches">"#);
    let articles = rows(&s["articles"]);
    if let Some(summary) = s["summary"].as_str() {
        html += &format!(
            r#"<b>자체 AI 요약 · {}</b><p class="ru-one">{}</p><small>요약과 원문이 다르면 원문을 따르세요.</small>"#,
            esc(&s["model"]),
            plain(summary)
        );
    } else {
        html += &format!("<b>관련 조항 {}개 · 원문 검색</b>", articles.len());
    }
    if s["interpret"] == true {
        let id = turn
            .map(|i| format!("ai-rule-cloud-{i}"))
            .unwrap_or("ru-find-cloud".into());
        html += &format!(
            r#"<p>적용 여부는 원문을 확인하세요. 외부 전송 전에 질문을 검토할 수 있습니다.</p><button id="{id}">정확한 해석 묻기(클라우드 AI)</button>"#
        );
    }
    for (j, item) in articles.iter().enumerate() {
        let open = if j == 0 { " open" } else { "" };
        html += &format!(
            r#"<details{open}><summary><small>{version}</small>{}</summary><div class="ai-original-rule">{}</div>"#,
            esc(&item["title"]),
            crate::reviews::markdown_table(raw(&item["body"]))
        );
        if let Some(i) = turn {
            html += &format!(r#"<button id="ai-rule-view-{i}-{j}">규율 칸에서 보기</button>"#);
        } else {
            html += &format!(
                r#"<button id="ru-see-{}">규율에서 위치 보기</button>"#,
                esc(&item["key"])
            );
        }
        html += "</details>";
    }
    html + "</section>"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_resolve_real_keys_in_current_edition() -> Result<(), &'static str> {
        let book = json!({"edition":0});
        let q = "규율 외부 보고는 몇 명이 해야 하지?";
        let mut model = json!({"edition":0,"provider":"ollama","model":"test","key":"bylaw-19","summary":"공식 보고는 2명이 함께 합니다.","body":"틀린 원문","title":"<script>"});
        let reply = answer(&book, q, Some(&model))?;
        let html = render(&reply, Some(2));
        assert!(
            html.contains("세칙 제19조")
                && html.contains("교수, 학과 사무실")
                && html.contains("ai-rule-view-2-0")
        );
        assert!(!html.contains("틀린 원문") && !html.contains("<script>"));
        assert!(html.contains("의결 전 초안") && html.contains("원문을 따르세요"));
        model["key"] = json!("bylaw-29");
        assert_eq!(answer(&book, q, Some(&model)), Err(search::NOT_FOUND));
        model["edition"] = json!(2);
        assert_eq!(answer(&book, q, Some(&model)), Err(STALE));
        assert_eq!(answer(&json!({"edition":2}), q, None), Err(STALE));
        Ok(())
    }

    #[test]
    fn no_model_and_interpretation_show_originals_only() -> Result<(), &'static str> {
        let d = json!({"edition":3,"source":DRAFT});
        let q = "긴급 조치에 해당하나요?";
        let reply = answer(&d, q, None)?;
        let html = render(&reply, None);
        assert!(html.contains("제3판 시행 중") && html.contains("ru-find-cloud"));
        assert!(!html.contains("자체 AI 요약"));
        assert_eq!(answer(&d, "세칙 제999조", None), Err(search::NOT_FOUND));
        assert!(render(&answer(&d, "외부 보고", None)?, None).contains("원문 검색"));
        Ok(())
    }
}

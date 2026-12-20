//! Advice is an independent view. No code here can change a draft, a
//! successful dry run, an expense total or the submission controls.
use crate::{assistant::name, view::plain};
use core_types::workspace::ReviewAdvice;
use serde::Deserialize;
use serde_json::Value;

pub fn slot(expense: bool, ready: bool) -> String {
    let id = if expense { "cost" } else { "doc" };
    let hint = if ready {
        "사용 가능한 모델을 확인하고 있습니다."
    } else if expense {
        "필수 항목을 입력하면 의견을 요청할 수 있습니다."
    } else {
        "규칙 검사를 통과한 저장본에 의견을 요청할 수 있습니다."
    };
    format!(
        r#"<section class="pc-advice" aria-label="AI 의견"><h3>AI 의견 <small>선택 사항</small></h3><div id="pc-{id}" aria-live="polite"><p>{hint}</p></div></section>"#
    )
}

#[derive(Deserialize)]
pub struct Report {
    pub provider: String,
    pub model: String,
    pub advice: ReviewAdvice,
}

#[derive(Default)]
pub struct Card {
    pub providers: Vec<(String, String)>,
    pub choice: String,
    pub note: String,
    pub result: Option<Report>,
    pub running: bool,
}

impl Card {
    pub fn configure(&mut self, usage: &Value) {
        self.providers.clear();
        self.note.clear();
        if usage["enabled"] == true {
            for row in usage["models"].as_array().into_iter().flatten() {
                if let (Some(p @ ("openai" | "anthropic" | "google")), Some(m)) =
                    (row["provider"].as_str(), row["model"].as_str())
                {
                    self.providers.push((p.into(), m.into()));
                }
            }
        }
        if self.providers.is_empty() {
            self.note =
                "사용 가능한 클라우드 AI가 없습니다. 규칙 검사만으로 제출할 수 있습니다.".into();
        } else if ["organisation", "personal"]
            .iter()
            .any(|k| usage[*k]["remaining_won"] == 0)
        {
            self.providers.clear();
            self.note = "클라우드 한도에 도달했습니다. 규칙 검사 결과는 유지됩니다.".into();
        }
        if !self.providers.iter().any(|(p, _)| *p == self.choice) {
            self.choice = self
                .providers
                .first()
                .map(|(p, _)| p.clone())
                .unwrap_or_default();
        }
    }

    pub fn render(&self, expense: bool) -> String {
        let key = if expense { "cost" } else { "doc" };
        let mut html = String::new();
        if self.running {
            return format!(
                r#"<p role="status">{}에서 검토 중입니다. 기다리지 않고 제출할 수 있습니다.</p><button id="pc-{key}-stop">검토 중단</button>"#,
                name(&self.choice)
            );
        }
        if let Some(report) = &self.result {
            html += &format!(
                "<small>{} · {}</small><dl>",
                name(&report.provider),
                plain(&report.model)
            );
            for (label, text) in [
                ("누락 항목", &report.advice.missing),
                ("첨부 자료", &report.advice.attachments),
                ("예산 항목 적합성", &report.advice.budget),
            ] {
                html += &format!("<dt>{label}</dt><dd>{}</dd>", plain(text));
            }
            html += "</dl><p>참고용 의견입니다. 승인과 금액은 사람이 확인합니다.</p>";
        }
        if !self.note.is_empty() {
            html += &format!("<p role=\"status\">{}</p>", plain(&self.note));
        }
        if self.providers.is_empty() {
            html += &format!(r#"<button id="pc-{key}-refresh">모델 다시 확인</button>"#);
            return html;
        }
        let data = if expense {
            "제목, 목적, 예정일, 예산 항목, 품목명과 견적서 첨부 여부를"
        } else {
            "저장된 서류 종류, 제목, 담당 부서와 본문을"
        };
        let label = if self.result.is_some() {
            "의견 다시 받기"
        } else {
            "AI 의견 받기"
        };
        html += &format!(
            r#"<p>요청하면 {data} 선택한 외부 AI에 보냅니다. 민감한 내용은 먼저 지워 주세요.</p>
            <div class="pc-actions"><select id="pc-{key}-provider" aria-label="서류 검토 모델">"#
        );
        for (p, m) in &self.providers {
            html += &format!(
                r#"<option value="{}" {}>{} · {}</option>"#,
                plain(p),
                if p == &self.choice { "selected" } else { "" },
                name(p),
                plain(m)
            );
        }
        html += &format!(r#"</select><button id="pc-{key}-ask">{label}</button></div>"#);
        html
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn advice_cannot_create_submission_controls() {
        let mut c = Card::default();
        c.configure(&json!({"enabled":true,"models":[{"provider":"ollama","model":"bad"},{"provider":"google","model":"test"}]}));
        assert_eq!(c.choice, "google");
        c.result = Some(Report {
            provider: "google".into(),
            model: "<tag>".into(),
            advice: ReviewAdvice {
                missing: "<button id=\"review-send\">제출</button>".into(),
                attachments: "첨부 없음".into(),
                budget: "검토 필요".into(),
            },
        });
        let h = c.render(false);
        assert!(!h.contains("<tag>") && !h.contains("id=\"review-send\"") && !h.contains("ollama"));
        assert!(
            h.contains("&lt;button") && h.contains("누락 항목") && h.contains("예산 항목 적합성")
        );
    }
    #[test]
    fn no_cloud_or_limit_only_disables_advice() {
        let mut c = Card::default();
        c.configure(&json!({"enabled":false}));
        assert!(!c.render(false).contains("pc-doc-ask"));
        c.configure(&json!({"enabled":true,"personal":{"remaining_won":0},"models":[{"provider":"openai","model":"test"}]}));
        assert!(c.render(true).contains("한도") && !c.render(true).contains("pc-cost-ask"));
    }
}

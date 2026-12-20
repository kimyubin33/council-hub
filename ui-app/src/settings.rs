//! Only settings admitted by the server have change controls.
use crate::{
    reviews::date,
    view::{icon, plain},
};
use core_types::ApprovalDecision;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct Settings {
    pub settings: Vec<Field>,
    changes: Vec<Change>,
    pub can_request: bool,
    suspended: bool,
}

#[derive(Deserialize)]
pub struct Field {
    key: String,
    label: String,
    unit: String,
    current: i32,
    revision: i32,
    minimum: i32,
    maximum: i32,
    pub pending: bool,
}

#[derive(Deserialize)]
struct Change {
    key: String,
    previous: i32,
    proposed: i32,
    reason: String,
    created_at: u64,
    president: ApprovalDecision,
    vice: ApprovalDecision,
    rejection: Option<String>,
    applied: bool,
}

impl Field {
    fn display(&self, value: i32) -> String {
        if self.key == "ai_cloud_enabled" {
            return if value == 1 { "켬" } else { "끔" }.to_owned();
        }
        format!("{value}{}", plain(&self.unit))
    }
    pub fn form(&self) -> String {
        format!(
            r#"<div class="policy review-dialog" id="policy">
          <div class="policy-summary"><b>{}</b><span>현재 {}</span></div>
          <label>변경할 값 ({})<input type="number" min="{}" max="{}" step="1" id="policy-value" placeholder="{} ~ {}" required></label>
          <label>변경 사유<textarea id="policy-reason" rows="3" maxlength="500" placeholder="변경이 필요한 이유를 입력하세요." required></textarea></label>
          <p>변경 전후 값과 사유는 모든 구성원이 읽을 수 있는 공식 서류로 남습니다. 비밀번호나 개인 정보는 적지 마세요.</p>
          <p id="policy-error" role="alert" hidden></p>
          <div class="decision-buttons"><button id="settings-back">돌아가기</button>
          <button id="settings-check" class="primary">요청 내용 확인</button></div></div>"#,
            plain(&self.label),
            self.display(self.current),
            if self.key == "ai_cloud_enabled" {
                "0 끔 · 1 켬".to_owned()
            } else {
                plain(&self.unit)
            },
            self.minimum,
            self.maximum,
            self.minimum,
            self.maximum
        )
    }
    pub fn proposal(&self, value: &str, reason: &str) -> Result<(Value, String), String> {
        let Ok(value) = value.parse::<i32>() else {
            return Err("변경할 값을 정수로 입력하세요.".into());
        };
        if !(self.minimum..=self.maximum).contains(&value) {
            return Err(format!(
                "{}부터 {} 사이로 입력하세요.",
                self.minimum, self.maximum
            ));
        }
        if value == self.current {
            return Err("현재 값과 다른 값을 입력하세요.".into());
        }
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > 500 || reason.chars().any(char::is_control)
        {
            return Err("변경 사유를 500자 이내 한 줄로 입력하세요.".into());
        }
        let body = json!({"key":self.key,"revision":self.revision,"value":value,"reason":reason});
        let preview = format!(
            r#"<div id="policy" class="policy review-dialog">
            <small>학생회 전체 계정</small><h3>{}</h3>
            <div class="policy-preview">{} {} <strong>{}</strong></div>
            <p class="policy-reason">{}</p>
            <p>학회장과 부학회장이 모두 승인하면 즉시 적용됩니다.</p>
            <div class="decision-buttons"><button id="settings-edit">수정</button>
            <button class="primary" id="settings-send">공동 결재 요청</button></div></div>"#,
            plain(&self.label),
            self.display(self.current),
            icon("arrow"),
            self.display(value),
            plain(reason)
        );
        Ok((body, preview))
    }
}

fn label(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::Approved => "승인",
        ApprovalDecision::Rejected => "반려",
        ApprovalDecision::Pending => "대기",
    }
}

impl Settings {
    pub fn view(&self, sent: bool) -> String {
        let mut out = String::from(
            r#"<section id="policy" class="policy"><div class="row"><h3>전체 계정에 적용 중</h3><button class="icon" id="settings-refresh" aria-label="설정 새로고침" title="새로고침">"#,
        );
        out += &icon("refresh");
        out += "</button></div>";
        if sent {
            out += r#"<p role="status" class="policy-sent">공동 결재를 요청했습니다. 두 사람이 승인할 때까지 현재 값이 유지됩니다.</p>"#;
        }
        if self.suspended {
            out += "<p>결재 대행 기간에는 설정 변경 요청과 승인이 중지됩니다.</p>";
        }
        for (i, field) in self.settings.iter().enumerate() {
            let action = if field.pending {
                r#"<span class="tag gold">검토 중</span>"#.to_owned()
            } else if self.can_request {
                format!(
                    r#"<button id="settings-field-{i}" aria-label="{} 변경 요청">변경 요청</button>"#,
                    plain(&field.label)
                )
            } else {
                String::new()
            };
            out += &format!(
                r#"<div class="policy-line"><span>{}</span><b>{}</b>{action}</div>"#,
                plain(&field.label),
                field.display(field.current)
            );
        }
        out += r#"<details class="policy-rules"><summary>세칙으로 정한 기한</summary>
        <p>결재 재알림 3일 · 대행 동의 절차 7일<br>영수증 촬영 3일 · 선지급 정산 14일</p>
        <small>세칙 개정 표결을 거쳐야 변경할 수 있습니다.</small></details>
        <h3>이번 임기 요청 이력</h3>"#;
        if self.changes.is_empty() {
            out += "<p>아직 변경 요청이 없습니다.</p>";
        }
        for change in &self.changes {
            let Some(field) = self.settings.iter().find(|f| f.key == change.key) else {
                continue;
            };
            let (status, style) = if change.applied {
                ("적용 완료", "done")
            } else if change.rejection.is_some() {
                ("반려", "returned")
            } else {
                ("검토 중", "waiting")
            };
            out += &format!(
                r#"<article class="policy-change"><div class="row"><strong>{}</strong><span class="{style}">{status}</span></div>
                <div>{} → {}</div><small>학회장 {} · 부학회장 {}　{}</small><p>{}</p>"#,
                plain(&field.label),
                field.display(change.previous),
                field.display(change.proposed),
                label(change.president),
                label(change.vice),
                date(change.created_at),
                plain(&change.reason)
            );
            if let Some(reason) = &change.rejection {
                out += &format!(r#"<p class="returned">반려 사유　{}</p>"#, plain(reason));
            }
            out += "</article>";
        }
        out + "</section>"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cloud_use_requires_an_explicit_zero_or_one_proposal() -> Result<(), serde_json::Error> {
        let field: Field = serde_json::from_value(json!({
            "key":"ai_cloud_enabled","label":"클라우드 AI 사용","unit":"",
            "current":0,"revision":0,"minimum":0,"maximum":1,"pending":false
        }))?;
        assert_eq!(field.display(0), "끔");
        assert_eq!(field.display(1), "켬");
        assert!(field.form().contains("0 끔 · 1 켬"));
        assert!(field.proposal("2", "외부 서비스 사용").is_err());
        assert!(
            field
                .proposal("1", "개인정보 가림과 비용 검토 완료")
                .is_ok()
        );
        Ok(())
    }

    #[test]
    fn settings_show_decisions_validate_values_and_escape_reasons() -> Result<(), serde_json::Error>
    {
        let mut data: Settings = serde_json::from_value(json!({
            "settings":[{"key":"session_days","label":"세션 무활동 만료","unit":"일","current":30,"revision":3,"minimum":1,"maximum":365,"pending":false}],
            "changes":[{"key":"session_days","previous":30,"proposed":14,"created_at":10,"reason":"<b>안내</b>","rejection":"<i>반려</i>",
                "president":"Rejected","vice":"Pending","applied":false}],
            "can_request":true,"suspended":false}))?;
        let html = data.view(false);
        assert!(html.contains("settings-field-0") && html.contains("&lt;i&gt;반려"));
        assert!(!html.contains("<b>안내"));
        let field = &data.settings[0];
        assert!(field.form().contains("policy-reason"));
        for (v, r) in [("30", "같음"), ("0", "범위"), ("7", " "), ("7.2", "숫자")] {
            assert!(field.proposal(v, r).is_err());
        }
        let Ok((body, preview)) = field.proposal("14", "<이유>") else {
            panic!()
        };
        assert_eq!(body["revision"], 3);
        assert!(preview.contains("&lt;이유&gt;"));
        data.settings[0].pending = true;
        assert!(!data.view(false).contains("settings-field-"));
        data.can_request = false;
        data.settings[0].pending = false;
        assert!(!data.view(false).contains("settings-field-"));
        Ok(())
    }
}

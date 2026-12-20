use super::*;
use crate::meeting::raw;

pub fn name(kind: &str) -> &'static str {
    match kind {
        "report" => "외부 보고",
        "joint" => "공동 과제",
        "special" => "임시 회의",
        "emergency" => "긴급 조치",
        _ => "결정",
    }
}
fn btn(action: &str, label: &str, primary: bool) -> String {
    let class = if primary { "primary" } else { "" };
    format!(r#"<button id="hb-c-{action}" class="{class}">{label}</button>"#)
}
fn tab(d: &Value) -> &str {
    raw(&d["tab"])
}
fn frame(s: String) -> String {
    format!(
        r#"<section class="hb-dialog cc-panel">{s}<p id="hb-note" role="status"></p></section>"#
    )
}
fn submitted(c: &Value, kind: &str) -> bool {
    rows(&c["actions"])
        .iter()
        .any(|a| a["kind"] == kind && a["me"] == true)
}
fn has(c: &Value, kind: &str) -> bool {
    rows(&c["actions"]).iter().any(|a| a["kind"] == kind)
}
fn writable(d: &Value, c: &Value) -> bool {
    rows(&d["write"]).contains(&c["room"])
}
fn linked(c: &Value) -> bool {
    !c["meeting"].is_null()
}
fn resolved(c: &Value) -> bool {
    matches!(raw(&c["phase"]), "draft" | "review" | "done")
}
fn review(c: &Value) -> bool {
    n(&c["requests"]) >= 4 && !resolved(c)
}
fn status(c: &Value) -> String {
    if c["kind"] == "emergency" && resolved(c) {
        return if n(&c["outcome"]["counts"][0]) >= 6 {
            "재승인"
        } else {
            "재논의 부결 · 효력 상실"
        }
        .into();
    }
    if resolved(c) {
        return "회의 처리 완료".into();
    }
    if review(c) && c["kind"] != "special" {
        return "재논의 중".into();
    }
    if linked(c) {
        return format!("회의 안건 {}", c["position"]);
    }
    match raw(&c["kind"]) {
        "joint" if has(c, "options") => "상정 대기".into(),
        "joint" if c["expired"] == true => "선택지 정리".into(),
        "joint" if submitted(c, "comment") => "의견 제출 완료".into(),
        "joint" => format!("{}까지 의견", esc(&c["due"])),
        "report" if c["solo"] == true => "단독 보고".into(),
        "report" if c["confirmed"] == 2 => "확인 완료".into(),
        "report" if has(c, "result") => format!("확인 {}/2명", c["confirmed"]),
        "report" if c["expired"] == true => "결과 기한 초과".into(),
        "report" if c["occurred"] == true => "결과 대기".into(),
        "report" => "보고 예정".into(),
        "emergency" if c["agreed"] != true => "공동 동의 대기".into(),
        "emergency" if n(&c["yes"]) >= 6 => "승인".into(),
        "emergency" if c["expired"] == true => "효력 상실".into(),
        "emergency" => "승인 표결 중".into(),
        "special" if c["requests"] == 4 => "소집 필요".into(),
        "special" => format!("요구 {}/4명", c["requests"]),
        _ => esc(&c["room_name"]),
    }
}
pub fn list(d: &Value) -> String {
    let kind = tab(d);
    let mut html = String::from(r#"<nav class="tabs">"#);
    for k in ["decision", "joint", "report", "special", "emergency"] {
        html += &format!(
            r#"<button id="hb-c-switch-{k}" aria-pressed="{}">{}</button>"#,
            k == kind,
            name(k)
        );
    }
    html += "</nav>";
    let help = match kind {
        "report" => {
            "보고 전에 일시와 내용을 등록하세요. 보고자 두 명이 확인한 결과는 공식 기록에 남습니다."
        }
        "joint" => {
            "전원이 표시된 기한 안에 의견을 남긴 뒤 진행 담당자가 선택지를 정리합니다. 다음 회의에서 표결합니다."
        }
        "special" => "같은 요구에 부장 4명이 동의하면 3일 이내의 임시 회의 후보를 제안합니다.",
        "emergency" => {
            "학회장과 부학회장이 동의한 조치를 전체 광장에 공지하고 72시간 동안 표결합니다."
        }
        _ => {
            "각 방에서 기록한 결정과 정정 이력입니다. 해당 방에 접근할 수 있는 구성원에게만 보입니다."
        }
    };
    html += &format!(r#"<p>{help}</p><div class="cc-tools">"#);
    let room = if d["room"].is_null() || kind != "decision" {
        &d["plaza"]
    } else {
        &d["room"]
    };
    if rows(&d["write"]).contains(room)
        && !(kind == "emergency" && d["lead"] == true || kind == "special" && d["lead"] == false)
    {
        html += &btn(
            "new",
            match kind {
                "report" => "보고 예정 등록",
                "special" => "임시 회의 요구",
                "emergency" => "긴급 조치 제안",
                "joint" => "공동 과제 등록",
                _ => "결정 기록",
            },
            true,
        );
        if kind == "report" {
            html += &btn("solo", "단독 보고 등록", false);
        }
    }
    html += &btn("reload", "새로고침", false);
    html += "</div>";
    let mut count = 0;
    for (i, c) in rows(&d["items"]).iter().enumerate() {
        if c["kind"] != kind
            || (kind == "decision" && !d["room"].is_null() && c["room"] != d["room"])
        {
            continue;
        }
        count += 1;
        let meta = if kind == "report" {
            format!("{} · {}", esc(&c["report_date"]), esc(&c["recipient"]))
        } else {
            format!("{} · {}", esc(&c["created"]), esc(&c["name"]))
        };
        html += &format!(
            r#"<button id="hb-c-open-{i}" class="cc-row"><span><b>{}</b><small>{meta}</small></span><em>{}</em></button>"#,
            esc(&c["title"]),
            status(c)
        );
    }
    if count == 0 {
        html += &empty("등록한 내용이 없습니다.");
    }
    frame(html)
}
fn area(key: &str, label: &str, limit: usize) -> String {
    format!(
        r#"<label>{label}<textarea rows="3" id="cc-{key}" maxlength="{limit}"></textarea></label>"#
    )
}
fn result_fields() -> String {
    area("sent", "전한 내용", 1500)
        + &area("reply", "들은 답", 1500)
        + &area("asked", "받은 요청", 1500)
}
fn eligibility() -> &'static str {
    r#"<label class="cc-ack"><input id="cc-eligible" type="checkbox"> 헌장 개정이나 직무 조정에 해당하지 않는 긴급한 운영 조치임을 확인합니다.</label>"#
}
pub fn form(d: &Value, solo: bool, today: &str) -> String {
    let kind = tab(d);
    let mut s = String::from(r#"<label>제목<input id="cc-title" maxlength="100"></label>"#);
    if kind == "report" {
        if !solo {
            s += r#"<label>담당 부서와 이번 순번<select id="cc-pair">"#;
            for (i, p) in rows(&d["pairs"]).iter().enumerate() {
                if d["lead"] == true && p["id"] != d["department"] {
                    continue;
                }
                s += &format!(
                    r#"<option value="{i}">{} · {} + {}</option>"#,
                    esc(&p["department"]),
                    esc(&p["chair_name"]),
                    esc(&p["lead_name"])
                );
            }
            s += "</select></label><small>학회장단과 해당 부서에서 한 명씩 번갈아 맡습니다. 서면 보고는 두 사람 모두 참조에 포함하세요.</small>";
        }
        s += &format!(
            r#"<div class="hb-pair"><label>보고 상대<input id="cc-recipient" maxlength="120"></label><label>일시 · 한국 시간<input id="cc-at" type="datetime-local" value="{today}"></label></div>"#
        );
    }
    if d["source"].is_object() {
        s += &format!(
            r#"<small>이 방의 메시지 원문을 결정으로 보관합니다.</small><p class="cc-copy">{}</p>"#,
            esc(&d["source"]["body"])
        );
    } else {
        let text = match kind {
            "emergency" => "조치 내용과 긴급한 이유",
            "joint" => "함께 논의할 문제",
            "special" => "임시 회의가 필요한 이유",
            "report" if solo => "혼자 보고한 이유",
            "report" => "보고할 내용",
            _ => "결정 내용",
        };
        s += &area("body", text, 2000);
    }
    if solo {
        s += &result_fields();
    }
    if kind == "emergency" {
        let limit = d["settings"]["urgent_won"].as_u64().unwrap_or(100000);
        s += &format!(
            r#"<label>비용 · 원 (최대 {limit}원)<input type="number" id="cc-amount" value="0" min="0" max="{limit}"></label>"#
        );
        s += eligibility();
    }
    if kind == "decision" && d["room"].is_null() {
        s += "<p>전체 광장에 기록됩니다.</p>";
    }
    let label = match kind {
        "emergency" => "첫 동의 남기기",
        "special" => "요구하기",
        _ => "등록하기",
    };
    s += &format!(
        r#"<footer>{}{}</footer>"#,
        btn("back", "취소", false),
        btn(
            &format!("save-{}", if solo { "solo" } else { kind }),
            label,
            true
        )
    );
    frame(s)
}
fn joint(c: &Value, write: bool) -> String {
    let mut s = format!(
        "<p>진행 담당 · {}<br>의견 마감 {}　선택지 정리 기한 {}</p>",
        esc(&c["facilitator"]),
        esc(&c["due"]),
        esc(&c["organize_by"])
    );
    if c["expired"] == true {
        let missing = rows(&c["missing"]).iter().map(esc).collect::<Vec<_>>();
        if !missing.is_empty() {
            s += &format!(
                r#"<p class="cc-warning">미제출 · {}<br>회의에서 먼저 발언합니다.</p>"#,
                missing.join(", ")
            );
        }
        if !has(c, "options") && write && c["manage"] == true {
            if c["organize_late"] == true {
                s += "<p>정리 기한이 지났습니다. 지금 선택지를 등록하세요.</p>";
            }
            s += &area("options", "표결 선택지 · 한 줄에 하나씩 2~8개", 980);
            s += &btn("save-options", "다음 회의 안건에 등록", true);
        }
    } else if write && !submitted(c, "comment") {
        s += &area("text", "내 의견 · 의견이 없어도 이유를 적어 주세요", 1000);
        s += &btn("save-comment", "의견 제출", true);
    }
    s
}
fn reports(c: &Value, write: bool) -> String {
    let mut s = format!(
        "<p>{} · {}<br>보고자 · {}</p>",
        esc(&c["report_date"]),
        esc(&c["recipient"]),
        esc(&c["reporters"])
    );
    if c["solo"] == true {
        s += &format!("<p>이번 달 단독 보고 {}회</p>", c["solo_month"]);
        if n(&c["solo_month"]) > 2 {
            s += "<p class=\"cc-warning\">정기 회의에서 단독 보고 사유를 확인하세요.</p>";
        }
    }
    let timing = if c["late"] == true {
        " · 기한 초과"
    } else {
        ""
    };
    s += &format!("<p>결과 등록 기한 {}{timing}</p>", esc(&c["due"]));
    if write && c["reporter"] == true && c["occurred"] == true {
        if !has(c, "result") {
            s += &result_fields();
            s += &btn("save-result", "보고 결과 등록", true);
        } else if c["solo"] != true && !submitted(c, "confirm") {
            s += &btn("save-confirm", "보고 결과 확인", true);
        }
    }
    s
}
fn emergency(c: &Value, write: bool) -> String {
    let mut s = format!("<p>비용 {}원</p>", c["amount"]);
    if c["agreed"] != true {
        if c["can_agree"] == true && write {
            s += eligibility();
            s += &btn("save-agree", "공동 동의 후 공지·표결 시작", true);
        }
        return s;
    }
    s += &format!(
        "<p>승인 마감 {} · {}명 참여 · 찬성 {}명 / 필요 6명</p>",
        esc(&c["due"]),
        c["voted"],
        c["yes"]
    );
    if resolved(c) {
        s += "<p>재논의 표결로 기존 승인 절차가 종료되었습니다.</p>";
        if n(&c["outcome"]["counts"][0]) < 6 {
            s += r#"<p class="cc-warning">효력 상실 · 지출 처리는 회의에서 정하세요.</p>"#;
        }
    } else if c["expired"] == true && n(&c["yes"]) < 6 {
        s += r#"<p class="cc-warning">효력 상실 · 되돌릴 수 있는 조치는 되돌리고 지출 처리는 회의에서 정하세요.</p>"#;
    } else if c["expired"] != true && write && !submitted(c, "ballot") {
        s += r#"<p>이해관계가 있으면 표결에 참여하지 마세요. 한 번 제출하면 바꿀 수 없습니다.</p><div class="cc-tools">"#;
        s += &btn("save-yes", "승인 찬성", true);
        s += &btn("save-no", "승인 반대", false);
        s += "</div>";
    }
    s
}
fn actions(c: &Value) -> String {
    let mut s = String::new();
    for a in rows(&c["actions"]) {
        let v = &a["value"];
        let (label, content) = match raw(&a["kind"]) {
            "options" => (
                "표결 선택지",
                rows(v).iter().map(esc).collect::<Vec<_>>().join(" / "),
            ),
            "correct" => ("정정", esc(v)),
            "result" => (
                "보고 결과",
                format!(
                    "전한 내용 · {}\n들은 답 · {}\n받은 요청 · {}",
                    esc(&v["sent"]),
                    esc(&v["reply"]),
                    esc(&v["asked"])
                ),
            ),
            "comment" => ("의견", esc(v)),
            "ballot" => (
                "내 투표",
                if v == true {
                    "찬성".into()
                } else {
                    "반대".into()
                },
            ),
            "agree" => ("공동 동의", String::new()),
            "request" => ("요구", String::new()),
            "confirm" => ("결과 확인", String::new()),
            _ => continue,
        };
        s += &format!(
            r#"<div class="cc-log"><small>{label} · {} · {}</small><p>{content}</p></div>"#,
            esc(&a["name"]),
            esc(&a["at"])
        );
    }
    s
}
fn petition(c: &Value, d: &Value, write: bool) -> String {
    let special = c["kind"] == "special";
    let mut s = String::new();
    if special && c["requests"] == 4 {
        let dates = rows(&c["candidates"])
            .iter()
            .map(esc)
            .collect::<Vec<_>>()
            .join(" / ");
        s += &format!("<p>임시 회의 후보 · {dates}</p>");
        if c["call_late"] == true {
            s += r#"<p class="cc-warning">소집 기한 3일을 넘겼습니다.</p>"#;
        }
    } else if review(c) {
        s += r#"<p class="cc-warning">재논의 중 · 다음 회의에서 다시 표결할 때까지 되돌릴 수 없는 실행을 보류하세요.</p>"#;
    }
    if n(&c["requests"]) < 4 {
        let label = if special {
            "임시 회의 요구"
        } else {
            "재논의 요구"
        };
        s += &format!("<p>{label} · 부장 {} / 4명</p>", c["requests"]);
        if write && d["lead"] == true && !submitted(c, "request") {
            s += &btn("save-request", label, true);
        }
    }
    s
}
fn outcome(c: &Value) -> String {
    let o = &c["outcome"];
    if !o.is_object() {
        return String::new();
    }
    let mut tally = Vec::new();
    let mut result = "과반 미달".to_owned();
    for (i, opt) in rows(&o["options"]).iter().enumerate() {
        let count = n(&o["counts"][i]);
        tally.push(format!("{} {count}표", esc(opt)));
        if c["kind"] == "emergency" {
            result = if n(&o["counts"][0]) >= 6 {
                "가결"
            } else {
                "부결"
            }
            .into();
        } else if o["decision"] == i
            || (o["decision"].is_null() && count * 2 > n(&o["attendance"]) && opt != "기권")
        {
            result = esc(opt);
        }
    }
    format!("<p>회의 표결 결과 · {result}<br>{}</p>", tally.join(" / "))
}
pub fn detail(d: &Value, c: &Value) -> String {
    let mut s = format!(
        r#"<div class="cc-tools">{}<small>{}</small>{}</div><h3>{}</h3><small>{} · {} · {}</small><p class="cc-copy">{}</p>"#,
        btn("back", "목록", false),
        status(c),
        btn("refresh", "새로고침", false),
        esc(&c["title"]),
        esc(&c["room_name"]),
        esc(&c["name"]),
        esc(&c["created"]),
        esc(&c["body"])
    );
    let write = writable(d, c);
    if linked(c) {
        s += &format!("<p>{} · 안건 {}</p>", esc(&c["meeting"]), c["position"]);
        s += &outcome(c);
    }
    s += &actions(c);
    let kind = raw(&c["kind"]);
    match kind {
        "joint" => s += &joint(c, write),
        "report" => s += &reports(c, write),
        "emergency" => s += &emergency(c, write),
        "decision" if write && (c["mine"] == true || d["lead"] == false) && c["requests"] == 0 => {
            s += "<details><summary>정정 기록 추가</summary>";
            s += &area("text", "정정 내용", 4000);
            s += &btn("save-correct", "정정 남기기", false);
            s += "</details>";
        }
        _ => {}
    }
    if matches!(kind, "special" | "decision") || (kind == "emergency" && c["agreed"] == true) {
        s += &petition(c, d, write);
    }
    let article = match kind {
        "special" => 18,
        "joint" => 12,
        "report" => {
            if c["solo"] == true {
                20
            } else {
                19
            }
        }
        "emergency" => 26,
        _ => 28,
    };
    s += &format!(
        r#"<footer><button id="hb-rule-{article}-council">세칙 제{article}조</button></footer>"#
    );
    frame(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn discussion_and_report_forms_are_scoped_and_escaped() {
        let mut d = json!({"lead":true,"plaza":"p","write":["p"],"tab":"joint","items":[{"kind":"joint","room":"p","title":"<활동>","body":"<script>","expired":false}]});
        assert!(list(&d).contains("&lt;활동&gt;"));
        let s = detail(&d, &d["items"][0]);
        assert!(!s.contains("<script>") && s.contains("save-comment"));
        d["tab"] = json!("report");
        assert!(form(&d, true, "").contains("cc-reply"));
        assert!(form(&d, false, "").contains("cc-pair"));
        d["tab"] = json!("emergency");
        assert!(!list(&d).contains("hb-c-new"));
        let c = json!({"kind":"emergency","room":"p","agreed":true,"expired":true,"yes":5,"requests":4});
        let s = detail(&d, &c);
        assert!(s.contains("효력 상실") && s.contains("실행을 보류") && !s.contains("save-yes"));
    }
}

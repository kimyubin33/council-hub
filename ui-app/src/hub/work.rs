use super::*;

#[cfg(test)]
mod tests;

fn amount(units: i64) -> String {
    if units % 2 == 0 {
        (units / 2).to_string()
    } else {
        format!("{}.5", units / 2)
    }
}
pub(super) fn chart(w: &Value, expanded: bool) -> String {
    let people = rows(&w["members"]);
    if people.is_empty() {
        return String::new();
    }
    let max = people
        .iter()
        .map(|m| n(&m["units"]))
        .max()
        .unwrap_or_default()
        .max(1);
    let avg = n(&w["total"]) as f64 / 2. / people.len() as f64;
    let count = people.iter().filter(|m| m["unbalanced"] == true).count();
    let flag = if w["paused"] == true {
        "시험 기간 · 점검 중지".to_owned()
    } else if count > 0 {
        format!("분담 불균형 {count}명")
    } else {
        "모두 기준 범위 안".into()
    };
    let mut html = format!(
        r#"<div class="wk-summary"><small>{} ~ {} · 평균 {avg:.2}</small><span>{flag}</span></div><div class="wk-members">"#,
        esc(&w["from"]),
        esc(&w["to"])
    );
    for p in people {
        let units = n(&p["units"]);
        let state = if p["unbalanced"] == true {
            "wk-alert"
        } else {
            ""
        };
        let help = if state.is_empty() {
            ""
        } else if units as f64 > 2. * avg {
            " · 분담 불균형, 평균의 1.5배 초과"
        } else {
            " · 분담 불균형, 평균의 절반 미만"
        };
        let name = esc(&p["name"]);
        let department = esc(&p["department"]);
        let total = amount(units);
        html += &format!(
            r#"<div class="wk-person {state}" title="{department} {name} · {total}{help}"><span>{name}<small>{department}</small></span><svg class="wk-track" aria-hidden="true"><rect height="7" rx="3.5" width="{:.2}%"/></svg><b>{total}</b></div>"#,
            100. * units as f64 / max as f64
        );
        if expanded {
            html += &format!(
                r#"<small class="wk-detail">담당 {} · 부담당 {} · 결재 {} · 진행 {}{help}</small>"#,
                amount(n(&p["primary_units"])),
                amount(n(&p["secondary_units"])),
                amount(n(&p["review_units"])),
                amount(n(&p["host_units"]))
            );
        }
    }
    html + "</div>"
}
pub fn detail(w: &Value) -> String {
    let mut html = format!(
        r#"<div class="hb-dialog wk-detail-view"><p>담당자는 무게 전부, 부담당자는 절반을 반영합니다. 시험 기간에 등록된 일과 그 기간의 결재·진행은 제외합니다.</p>{}<h3>시험 기간</h3>"#,
        chart(w, true)
    );
    let dates = rows(&w["periods"]);
    if dates.is_empty() {
        html += "<p>등록한 시험 기간이 없습니다.</p>";
    }
    for date in dates {
        html += &format!("<p>{}부터 14일간</p>", esc(date));
    }
    html += r#"<div class="wk-buttons"><button id="hb-rule-6">세칙 제6조</button>"#;
    if w["chair"] == true {
        html += r#"<button id="hb-edit-exams">시험 기간 설정</button>"#;
    }
    html + "</div></div>"
}
pub fn exam_editor(w: &Value) -> String {
    let mut html = String::from(
        r#"<div class="hb-dialog"><p>이번 임기의 중간·기말 시험 시작일을 입력하세요. 각 시작일부터 14일간 분담 점검을 쉽니다. 날짜를 비우면 해당 기간을 제외 목록에서 지웁니다.</p><div class="hb-pair">"#,
    );
    for i in 0..4 {
        html += &format!(
            r#"<label>시험 시작일 {}<input id="hb-exam-{i}" type="date" value="{}"></label>"#,
            i + 1,
            esc(&w["periods"][i])
        );
    }
    html + r#"</div><p id="hb-note" role="alert"></p><button id="hb-load">돌아가기</button> <button class="primary" id="hb-save-exams">저장</button></div>"#
}
pub(super) fn controls(t: &Value, v: &Value) -> String {
    let id = esc(&t["id"]);
    let mut html = String::new();
    let stage = n(&t["stage"]);
    let op = |k: &str, title: &str| format!(r#"<button id="hb-work-{k}-{id}">{title}</button>"#);
    let paired = t["backup_id"].is_string() && t["weight"].is_number();
    let mut buttons = String::new();
    if !paired {
        return "<small>이전 등록분 · 배정 정보 없음</small>".into();
    }
    if stage > 0 {
        let note = match stage {
            1 => "기한 초과",
            2 => "다음 회의에서 상황 설명",
            3 => "회의에서 재배정 논의",
            _ => "직무 조정 안건 논의",
        };
        html += &format!(r#"<small class="wk-stage">{stage}단계 · {note}</small>"#);
        buttons += &format!(r#"<button id="hb-rule-8-{id}">세칙 제8조</button>"#);
    }
    if t["done"] == true {
        if t["mine"] == true {
            buttons += &op("weight", "무게 수정");
        }
    } else if t["handoff"].is_string() {
        let waiting = t["handoff"] == "requested";
        let note = if waiting {
            "넘김 요청 중"
        } else {
            "부담당자가 보류 · 재배정 협의"
        };
        html += &format!(
            r#"<small class="wk-stage">{note} · {}</small>"#,
            esc(&t["reason"])
        );
        if waiting && t["alternate"] == true {
            buttons += &op("accept", "맡기");
            buttons += &op("decline", "맡기 어려움");
        }
        if t["mine"] == true {
            buttons += &op("cancel", "요청 취소");
        }
    } else if t["mine"] == true && n(&t["days"]) >= 0 {
        buttons += &op("request", "넘김 요청");
    }
    if (stage >= 3 || t["handoff"] == "declined")
        && (v["chair"] == true
            || ["owner_id", "backup_id"]
                .iter()
                .all(|k| rows(&v["people"]).iter().any(|p| p["id"] == t[*k])))
    {
        buttons += &op("reassign", "재배정");
    }
    if let Some(mid) = t["minutes_id"].as_str() {
        buttons += &format!(
            r#"<button id="hb-source-{}-move-{id}">재배정 회의록</button>"#,
            plain(mid)
        );
    }
    if !buttons.is_empty() {
        html += &format!(r#"<div class="wk-buttons">{buttons}</div>"#);
    }
    html
}
pub fn form(t: &Value, v: &Value, k: &str, today: &str) -> String {
    let mut s = format!(
        r#"<div class="hb-dialog"><h3>{}</h3><p>담당 {} · 부담당 {} · 기한 {}</p>"#,
        esc(&t["title"]),
        esc(&t["owner"]),
        esc(&t["backup"]),
        esc(&t["due"])
    );
    let name = match k {
        "request" => {
            s += r#"<label>넘김 사유<input id="hb-reason" maxlength="160" placeholder="기한을 지키기 어려운 이유를 한 줄로 적어 주세요."></label><p>부담당자가 수락할 때까지 담당자는 바뀌지 않습니다.</p>"#;
            "부담당자에게 요청"
        }
        "accept" => {
            s += "<p>이 일을 맡으면 기존 담당자는 부담당자로 바뀝니다. 기한과 무게는 그대로입니다.</p>";
            "맡기"
        }
        "cancel" => {
            s += "<p>요청을 취소하면 원래 담당과 기한을 적용합니다.</p>";
            "요청 취소"
        }
        "decline" => {
            s += "<p>기존 담당자와 학회장단에 재배정이 필요하다고 알립니다.</p>";
            "재배정 요청"
        }
        "weight" => {
            s += &format!(
                r#"<p>현재 무게 {} · 수정 이력은 감사 기록에 남습니다.</p><label>실제로 든 품<select id="hb-weight">{}</select></label>"#,
                n(&t["weight"]),
                weights(n(&t["weight"]))
            );
            "무게 수정"
        }
        "reassign" => {
            let mut opts = String::from(r#"<option value="">선택하세요</option>"#);
            for p in rows(&v["people"]) {
                opts += &format!(
                    r#"<option value="{}">{} {}</option>"#,
                    esc(&p["id"]),
                    esc(&p["name"]),
                    esc(&p["department"])
                );
            }
            s += &format!(
                r#"<div class="hb-pair"><label>새 담당자<select id="hb-owner">{opts}</select></label><label>새 부담당자<select id="hb-backup">{opts}</select></label></div><label>새 기한<input id="hb-due" type="date" min="{today}" value="{today}"></label>"#
            );
            if n(&t["stage"]) >= 3 {
                s += r#"<label>재배정을 결정한 확정 회의록<input id="hb-link" maxlength="120" placeholder="회의록 제목으로 검색"></label><select id="hb-record"><option value="">회의록을 선택하세요</option></select>"#;
            }
            "재배정 확정"
        }
        _ => return String::new(),
    };
    s + &format!(
        r#"<p id="hb-note" role="alert"></p><button id="hb-cancel">목록</button> <button id="hb-confirm-{k}-{}" class="primary">{name}</button></div>"#,
        esc(&t["id"])
    )
}
pub fn weights(current: i64) -> String {
    let mut s = String::new();
    for (n, label) in [
        (1, "30분 이내"),
        (2, "반나절"),
        (3, "하루 이상"),
        (5, "여러 날 조율"),
    ] {
        let selected = if n == current { " selected" } else { "" };
        s += &format!(r#"<option value="{n}"{selected}>{n} · {label}</option>"#);
    }
    s
}

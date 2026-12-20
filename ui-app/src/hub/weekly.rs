use super::*;

fn hour(value: &Value) -> String {
    let minute = n(value);
    format!("{:02}:{:02}", minute / 60, minute % 60)
}
fn counts(w: &Value) -> String {
    let all = rows(&w["notes"]);
    let done = all.iter().filter(|p| p["entry"].is_object()).count();
    format!("{done}/{}명 제출", all.len())
}
pub fn my_note(week: &Value) -> &Value {
    rows(&week["notes"])
        .iter()
        .find(|p| p["me"] == true)
        .map_or(&Value::Null, |p| &p["entry"])
}
pub fn summary(data: &Value) -> String {
    if data["config"].is_null() {
        return empty(if data["chair"] == true {
            "첫 회의 일시와 주기를 설정하세요."
        } else {
            "학회장단이 첫 회의 일시를 정하면 여기에 표시됩니다."
        });
    }
    let w = &data["weeks"][0];
    if w["current"] != true {
        return empty("이번 주에 예정된 일정이 없습니다.");
    }
    if !w["regular_on"].is_null() {
        return format!(
            r#"<div class="hb-line"><span>정기 회의</span><b>{} {}</b></div><p>전체 광장 회의 모드에서 참석하세요.</p>"#,
            esc(&w["regular_on"]),
            hour(&w["at_minute"])
        );
    }
    let msg = if my_note(w).is_null() {
        "내 점검 작성하기"
    } else {
        "내 점검 제출 완료"
    };
    format!(
        r#"<div class="hb-line"><span>{msg}</span><b>{}</b></div><p>{} 일요일까지 · 한국 시간</p>"#,
        counts(w),
        esc(&w["sunday"])
    )
}
fn setup(data: &Value) -> String {
    let c = &data["config"];
    let (label, help, at) = if c.is_null() {
        (
            "첫 정기 회의 설정",
            "오늘부터 임기 안에서 첫 회의 날짜를 고르세요. 이번 주부터 일정이 생성됩니다.",
            "18:00".to_owned(),
        )
    } else {
        (
            "일정 변경",
            "변경은 다음 월요일부터 적용됩니다. 다음 주 이후의 첫 회의 날짜를 고르세요.",
            hour(&c["at_minute"]),
        )
    };
    let four = if c["every_weeks"] == 4 {
        " selected"
    } else {
        ""
    };
    let open = if c.is_null() { " open" } else { "" };
    format!(
        r#"<details class="cw-config"{open}><summary>{label}</summary><p>{help}</p>
        <div class="hb-pair"><label>첫 회의 날짜<input id="hb-first-day" type="date" min="{}"></label>
        <label>시작 시간 · 한국 시간<input id="hb-at" type="time" value="{at}"></label></div>
        <label>반복 주기<select id="hb-every"><option value="2">학기 중 · 2주마다</option><option value="4"{four}>방학 중 · 4주마다</option></select></label>
        <button id="hb-save-schedule" class="primary">일정 저장</button></details>"#,
        esc(&data["today"])
    )
}
const FIELDS: [(&str, &str); 3] = [
    ("finished", "한 일"),
    ("planned", "할 일"),
    ("blocked", "막힌 일"),
];
fn week(w: &Value) -> String {
    let current = w["current"] == true;
    let mut html = if current {
        "<section><h3>이번 주</h3>".to_owned()
    } else {
        format!(
            r#"<details><summary>{} ~ {} · {}</summary>"#,
            esc(&w["monday"]),
            esc(&w["sunday"]),
            if w["regular_on"].is_null() {
                counts(w)
            } else {
                "정기 회의".into()
            }
        )
    };
    if !w["regular_on"].is_null() {
        html += &format!(
            "<p>{} {} 정기 회의 · 전체 광장</p>",
            esc(&w["regular_on"]),
            hour(&w["at_minute"])
        );
        if current {
            html += "<small>학회장단이 전체 광장에서 회의를 소집하면 참석할 수 있습니다. 이번 주에는 주간 점검을 받지 않습니다.</small>";
        }
    } else {
        if current {
            let note = my_note(w);
            html += &format!(
                "<p>일요일({})이 끝나기 전까지 세 줄을 남겨 주세요. 마감 전에는 수정할 수 있고, 학생회 구성원에게 공개됩니다.</p>",
                esc(&w["sunday"])
            );
            for (key, title) in FIELDS {
                html += &format!(
                    r#"<label>{title}<input id="hb-{key}" maxlength="300" value="{}"></label>"#,
                    esc(&note[key])
                );
            }
            let label = if note.is_null() {
                "주간 점검 제출"
            } else {
                "점검 내용 수정"
            };
            html += &format!(
                r#"<button id="hb-save-weekly" class="primary">{label}</button><h3>구성원 점검 · {}</h3>"#,
                counts(w)
            );
        }
        for p in rows(&w["notes"]) {
            let name = esc(&p["name"]);
            let who = if p["me"] == true { " · 나" } else { "" };
            if p["entry"].is_null() {
                let status = if current { "작성 전" } else { "미제출" };
                html += &format!(
                    r#"<div class="hb-line"><span>{name}{who}</span><small>{status}</small></div>"#
                );
            } else {
                html += &format!(r#"<details><summary>{name}{who} · 제출 완료</summary>"#);
                for (key, title) in FIELDS {
                    html += &format!("<p><small>{title}</small>　{}</p>", esc(&p["entry"][key]));
                }
                html += "</details>";
            }
        }
    }
    html += if current { "</section>" } else { "</details>" };
    html
}
pub fn dialog(data: &Value) -> String {
    let mut body = String::from(r#"<div class="hb-dialog cw-panel">"#);
    let c = &data["config"];
    if c.is_object() {
        body += &format!(
            r#"<div class="hb-line"><span>정기 회의 · {}주마다</span><b>{}부터 {}</b></div>"#,
            n(&c["every_weeks"]),
            esc(&c["first_day"]),
            hour(&c["at_minute"])
        );
        if !data["upcoming"].is_null() {
            body += &format!("<small>다음 회의일 {}</small>", esc(&data["upcoming"]));
        }
    } else if data["chair"] != true {
        body += &summary(data);
    }
    if !data["report_next"].is_null() {
        body += &format!(
            r#"<p class="wk-stage">최근 공식 보고 결과를 두 번 연속 등록했습니다. 다음 순번으로 {} 님을 권합니다. (세칙 제10조)</p>"#,
            esc(&data["report_next"])
        );
    }
    if data["chair"] == true {
        body += &setup(data);
    }
    for (i, w) in rows(&data["weeks"]).iter().enumerate() {
        if i == 1 {
            body += "<h3>지난 4주</h3>";
        }
        body += &week(w);
    }
    body + r#"<p id="hb-note" role="status"></p><footer><button id="hb-rule-13-weekly">세칙 제13조</button><button id="hb-rule-15-weekly">회의 순서</button></footer></div>"#
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn weekly_form_is_scoped_and_escapes_shared_notes() {
        let mut d = json!({"config":{"every_weeks":2,"first_day":"2026-09-01","at_minute":1140},"weeks":[
            {"current":true,"notes":[{"name":"나","me":true,"entry":{"finished":"<태그>","planned":"회의","blocked":"없음"}}]},
            {"current":false,"notes":[{"name":"다른 부장","entry":null}]}]});
        let html = dialog(&d);
        assert!(
            !html.contains("hb-save-schedule")
                && html.contains("미제출")
                && !html.contains("<태그>")
        );
        assert!(summary(&d).contains("1/1명 제출"));
        d["chair"] = json!(true);
        d["weeks"][0]["regular_on"] = json!("2026-09-01");
        let html = dialog(&d);
        assert!(
            html.contains("19:00")
                && html.contains("hb-save-schedule")
                && !html.contains("hb-save-weekly")
        );
    }
}

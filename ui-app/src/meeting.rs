//! Room banners, ballot cards and the shared minutes preview. Only the
//! server decides who may post, attend, vote, or publish official minutes.
use crate::view::plain;
use serde_json::Value;

pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn raw(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn esc(v: &Value) -> String {
    plain(raw(v))
}
pub fn phase(v: &Value) -> &'static str {
    match raw(&v["phase"]) {
        "lobby" => "참석 확인",
        "live" => "회의 중",
        "draft" => "회의록 작성",
        "review" => "확인 중",
        "done" => "확정",
        _ => "취소",
    }
}
pub fn online(m: &Value) -> usize {
    rows(&m["members"])
        .iter()
        .filter(|p| p["online"] == true && (m["phase"] == "lobby" || p["attended"] == true))
        .count()
}
pub fn banner(data: &Value) -> (String, String) {
    let m = &data["meeting"];
    let state = raw(&m["phase"]);
    let mut tools = String::new();
    if !rows(&data["recent"]).is_empty() {
        tools += r#"<button id="mt-history">회의 목록</button>"#;
    }
    if data["can_call"] == true && !matches!(state, "lobby" | "live") {
        tools += r#"<button id="mt-create" class="primary">회의 시작</button>"#;
    }
    if !matches!(state, "lobby" | "live" | "draft" | "review") {
        return (tools, String::new());
    }
    let title = esc(&m["title"]);
    let n = online(m);
    let mut buttons = String::new();
    let mut tag = phase(m).to_string();
    let mut line = title.clone();
    let host = m["host"] == true;
    let joined = m["joined"] == true;
    let can_join = m["invited"] == true && (state == "lobby" || m["attending"] == true);
    if matches!(state, "lobby" | "live") {
        tag += &format!(" · 접속 {n}명");
        if !m["regular_on"].is_null() {
            let role = if state == "lobby" {
                "진행 예정"
            } else {
                "진행"
            };
            tag += &format!(" · {role} {}", esc(&m["facilitator"]));
        }
        if !joined && can_join {
            buttons += r#"<button class="primary" id="mt-join">참석하기</button>"#;
        }
    }
    match state {
        "lobby" => {
            if n < 7 {
                tag += " / 최소 7명";
            }
            if host && joined {
                let yes = rows(&m["members"])
                    .iter()
                    .filter(|p| p["online"] == true && p["consent"] == true)
                    .count();
                let disabled = if n < 7 || (m["late"] == true && yes * 2 <= n) {
                    " disabled"
                } else {
                    ""
                };
                buttons +=
                    &format!(r#"<button class="primary" id="mt-start"{disabled}>개회</button>"#);
            }
            buttons += r#"<button id="mt-info">안건·참석자</button>"#;
        }
        "live" => {
            let pos = m["position"].as_u64().unwrap_or(1) as usize;
            let agenda = rows(&m["agenda"]);
            line = format!(
                "안건 {pos}/{} · {}",
                agenda.len(),
                esc(&m["agenda"][pos - 1])
            );
            let polls = rows(&m["polls"]);
            let open = polls.iter().any(|p| p["closed"] == false);
            if m["opinions"].is_object() {
                let label = if m["opinions"]["released"] == false && m["executive"] == true {
                    "부장 의견 대기"
                } else if m["opinions"]["sent"] == true {
                    "의견 보기"
                } else {
                    "의견 남기기"
                };
                buttons += &format!(r#"<button id="mt-opinions">{label}</button>"#);
            } else if host && joined {
                buttons += r#"<button id="mt-collect">의견 받기</button>"#;
            }
            if !polls.is_empty() {
                buttons += r#"<button id="mt-results">표결 보기</button>"#;
            }
            if host && !open && m["linked"]["voted"] != true {
                let disabled = if n < 7 || !joined { " disabled" } else { "" };
                buttons += &format!(r#"<button id="mt-new-vote"{disabled}>표결</button>"#);
            }
            if host && !open && m["linked"]["voted"] != false {
                if pos < agenda.len() {
                    buttons += r#"<button id="mt-next">다음 안건</button>"#;
                }
                if (m["regular_on"].is_null() || pos >= 5) && pos >= rows(&m["briefing"]).len() {
                    buttons += r#"<button id="mt-end">회의 종료</button>"#;
                }
            }
            buttons += r#"<button id="mt-info">상세</button>"#;
        }
        "draft" if host => {
            buttons += r#"<button id="mt-edit" class="primary">회의록 작성</button>"#
        }
        "review" => {
            let attended = rows(&m["members"])
                .iter()
                .filter(|p| p["attended"] == true)
                .count();
            let count = rows(&m["members"])
                .iter()
                .filter(|p| p["confirmed"] == true)
                .count();
            tag = format!("회의록 확인 {count}/{attended}");
            if m["attending"] == true {
                buttons += r#"<button id="mt-review">회의록 보기</button>"#;
            }
        }
        _ => buttons += r#"<button id="mt-info">상세</button>"#,
    }
    let html = format!(
        r#"<div class="mt-caption"><small>{tag}</small><b title="{title}">{line}</b></div><div class="mt-actions">{buttons}</div>"#
    );
    (tools, html)
}

pub fn poll(p: &Value, m: &Value, actions: bool) -> String {
    let mode = if p["secret"] == true {
        "무기명"
    } else {
        "기명"
    };
    let status = if p["closed"] == true {
        "마감"
    } else {
        "표결 중"
    };
    let mut html = format!(
        r#"<section class="mt-ballot"><small>안건 {} · {mode} · {status}</small><h3>{}</h3><p>참여 {} / {}명 · {} 마감</p>"#,
        p["position"],
        esc(&p["title"]),
        p["cast"],
        p["total"],
        esc(&p["until"])
    );
    if p["rule"].as_str().is_some_and(|r| r != "general") {
        html += &format!("<p>{}</p>", esc(&p["criterion"]));
        if !p["subject"].is_null() {
            html += &format!("<small>당사자 · {} (표결 제외)</small>", esc(&p["subject"]));
        }
    }
    if p["closed"] == true {
        let total = p["cast"].as_u64().unwrap_or(0).max(1);
        for (i, opt) in rows(&p["options"]).iter().enumerate() {
            let n = p["counts"][i].as_u64().unwrap_or_default();
            html += &format!(
                r#"<div class="mt-tally"><span>{}</span><progress value="{n}" max="{total}"></progress><b>{n}표</b></div>"#,
                esc(opt)
            );
        }
        html += &format!("<strong>{}</strong>", esc(&p["result"]));
        for name in rows(&p["named"]) {
            html += &format!("<small>{}</small>", esc(name));
        }
        if actions
            && p["tie"] == true
            && m["phase"] == "live"
            && m["president"] == true
            && m["attending"] == true
            && p["excluded"] == false
        {
            html += r#"<p>동수 안건에 대한 학회장 결정을 남기세요.</p><button id="mt-decide-0">찬성 결정</button> <button id="mt-decide-1">반대 결정</button>"#;
        }
    } else if actions {
        if p["voted"] == true {
            html += "<strong>투표를 마쳤습니다.</strong>";
        } else if p["excluded"] == true {
            html += "<p>이해관계가 있어 이번 표결에서 제외됐습니다.</p>";
        } else if m["attending"] == true && m["joined"] == true && online(m) >= 7 {
            html += r#"<div class="mt-options">"#;
            for (i, opt) in rows(&p["options"]).iter().enumerate() {
                html += &format!(r#"<button id="mt-choice-{i}">{}</button>"#, esc(opt));
            }
            html += "</div><small>한 번 투표하면 바꿀 수 없습니다.</small>";
        } else {
            html += "<p>참석자 7명 이상이 접속해야 참석자가 투표할 수 있습니다.</p>";
        }
        if m["host"] == true && p["cast"] == p["total"] {
            html += r#"<button id="mt-close" class="primary">전원 투표 완료 · 마감</button>"#;
        }
    }
    html + "</section>"
}

pub fn suggestion(m: &Value, r: &Value) -> String {
    let mut html = format!(
        r#"<header><b>초안 미리보기</b><small>{} · {}</small></header>"#,
        crate::assistant::name(raw(&r["provider"])),
        esc(&r["model"])
    );
    for (i, n) in rows(&r["notes"]).iter().enumerate() {
        html += &format!(
            r#"<article><strong>{}. {}</strong><p>논의 · {}</p><p>결정 · {}</p></article>"#,
            i + 1,
            esc(&m["agenda"][i]),
            esc(&n["discussion"]),
            esc(&n["decision"])
        );
    }
    html += r#"<button id="mt-ai-fill">빈칸에 반영</button>"#;
    for (i, t) in rows(&r["tasks"]).iter().enumerate() {
        let owner = rows(&m["members"])
            .iter()
            .find(|p| p["attended"] == true && p["id"] == t["owner"])
            .map(|p| esc(&p["name"]))
            .unwrap_or_else(|| "담당자 확인 필요".into());
        let due = t["due"]
            .as_str()
            .map(plain)
            .unwrap_or_else(|| "기한 확인 필요".into());
        html += &format!(
            r#"<article class="mt-ai-controls"><div><strong>{}</strong><p>{owner} · {due}</p></div><button id="mt-ai-task-{i}">할 일 추가</button></article>"#,
            esc(&t["title"])
        );
    }
    html += r#"<p id="mt-ai-note" role="status">직접 작성한 내용은 유지됩니다. 아래의 실제 표결 결과와 대조하세요.</p><button id="mt-ai-refresh">초안 닫기</button>"#;
    html
}

pub fn minutes(m: &Value) -> String {
    let mut body = format!(
        "<h3>{}</h3><small>{} ~ {}</small>",
        esc(&m["title"]),
        esc(&m["started"]),
        esc(&m["ended"])
    );
    for (i, name) in rows(&m["agenda"]).iter().enumerate() {
        let note = &m["minutes"]["notes"][i];
        if let Some(brief) = rows(&m["briefing"]).get(i) {
            body += &format!("<p>개회 당시 · {}</p>", esc(brief));
        }
        body += &format!(
            r#"<section class="mt-note"><b>{}. {}</b><small>논의 요지</small><p>{}</p><small>결정 사항</small><p>{}</p></section>"#,
            i + 1,
            esc(name),
            esc(&note["discussion"]),
            esc(&note["decision"])
        );
        for p in rows(&m["polls"]).iter().filter(|p| p["position"] == i + 1) {
            body += &poll(p, m, false);
        }
    }
    for task in rows(&m["minutes"]["tasks"]) {
        let owner = rows(&m["members"])
            .iter()
            .find(|u| u["id"] == task["owner"])
            .map_or_else(String::new, |u| esc(&u["name"]));
        let support = rows(&m["members"])
            .iter()
            .find(|u| u["id"] == task["backup"])
            .map_or_else(String::new, |u| {
                format!(
                    " · 부담당 {} · 무게 {}",
                    esc(&u["name"]),
                    task["weight"].as_i64().unwrap_or_default()
                )
            });
        body += &format!(
            "<p>할 일 · {}<br>담당 {owner}{support} · {}</p>",
            esc(&task["title"]),
            esc(&task["due"])
        );
    }
    body += "<h3>참석자 확인</h3>";
    for p in rows(&m["members"]).iter().filter(|p| p["attended"] == true) {
        let status = if p["deemed"] == true {
            "기한 경과"
        } else if p["confirmed"] == true {
            "확인"
        } else {
            "대기"
        };
        body += &format!(
            r#"<span class="tag">{} · {status}</span> "#,
            esc(&p["name"])
        );
    }
    if m["phase"] == "done" {
        body += &format!(
            "<p>공식 기록에 등록했습니다. 할 일 {}건을 생성했습니다.</p>",
            rows(&m["registered_tasks"]).len()
        );
        body += r#"<button id="mt-record" class="primary">공식 회의록 열기</button>"#;
    } else {
        body += &format!(
            "<p>{}까지 확인해 주세요. 게시 후 72시간이 지나면 미응답자도 확인한 것으로 처리됩니다.</p>",
            esc(&m["confirm_by"])
        );
        if m["host"] == true {
            body += r#"<button id="mt-revise">수정본 작성</button> "#;
        }
        if m["attending"] == true && m["confirmed"] == false {
            body += r#"<button class="primary" id="mt-confirm">이 회의록 확인</button>"#;
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn suggested_minutes_are_escaped_and_do_not_offer_publication() {
        let m = json!({"agenda":["<script>"],"members":[{"attended":true,"id":"x","name":"민지"}]});
        let r = json!({"notes":[{"discussion":"<img>","decision":"승인 확인"}],"tasks":[{"owner":"x","title":"담당 업무"}]});
        let h = suggestion(&m, &r);
        assert!(h.contains("&lt;img&gt;") && h.contains("민지") && h.contains("기한 확인 필요"));
        assert!(!h.contains("<script>") && !h.contains("mt-post"));
    }
    #[test]
    fn banner_checks_real_attendance() {
        let mut m = json!({"phase":"lobby","host":true,"title":"<제목>","joined":true,"members":vec![json!({"online":true,"consent":true});6]});
        let data = json!({"meeting":m,"recent":[{}]});
        let (_, bar) = banner(&data);
        assert!(bar.contains("disabled") && bar.contains("&lt;제목&gt;"));
        m["members"] = json!(vec![json!({"online":true,"consent":true}); 7]);
        assert!(!banner(&json!({"meeting":m})).1.contains("disabled"));
    }
    #[test]
    fn minutes_escape_names_and_ballots_hide_open_counts() {
        let p = json!({"position":1,"title":"<표결>","options":["찬성","반대"],"closed":false,"counts":[4,2],"secret":true,"voted":true});
        let html = poll(&p, &Value::Null, true);
        assert!(html.contains("무기명") && !html.contains("4표") && !html.contains("<표결>"));
        let m = json!({"title":"<b>","agenda":["<안건>"],"minutes":{"notes":[{"discussion":"<script>","decision":"결정"}]},"attending":true,"confirmed":false,"phase":"review"});
        let html = minutes(&m);
        assert!(html.contains("mt-confirm") && html.contains("&lt;script&gt;"));
    }
}

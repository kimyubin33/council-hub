//! Dashboard cards use only the server's term- and user-scoped projections.
use crate::{
    calendar::{date, time},
    meeting::{esc, rows},
    opening::won,
    view::{icon, plain},
};
use serde_json::Value;
pub mod council;
pub mod weekly;
pub mod work;

fn n(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}
fn total(v: &Value) -> String {
    format!(r#"<strong>{}</strong>건"#, n(v))
}
fn card(title: &str, glyph: &str, action: &str, body: String) -> String {
    let h = format!("<span>{}{title}</span>", icon(glyph));
    let heading = if action.is_empty() {
        format!("<h2>{h}</h2>")
    } else {
        format!(
            r#"<button id="{action}" class="hb-link">{h}{}</button>"#,
            icon("chevron")
        )
    };
    format!(r#"<section class="glass hb-card">{heading}{body}</section>"#)
}
fn empty(s: &str) -> String {
    format!(r#"<p class="hb-clear">{s}</p>"#)
}
fn tally(title: &str, v: &Value) -> String {
    format!(
        r#"<div class="hb-line"><span>{title}</span><b>{}</b></div>"#,
        n(v)
    )
}
pub fn dashboard(h: &Value) -> String {
    if h.is_null() {
        return empty("현황을 불러오고 있습니다…");
    }
    if h["error"] == true {
        return r#"<button id="hb-retry">현황 다시 불러오기</button>"#.into();
    }
    if h["count"].is_null() {
        return String::new();
    }
    let mut s = String::from(r#"<div class="hb-grid">"#);
    let mut pending = total(&h["count"]);
    for p in rows(&h["pending"]) {
        pending += &format!(
            r#"<button class="hb-line" id="hb-doc-{}"><span>{}</span>{}</button>"#,
            esc(&p["id"]),
            esc(&p["title"]),
            icon("chevron")
        );
    }
    if n(&h["count"]) == 0 {
        pending += &empty("기다리는 결재가 없습니다.")
    }
    s += &card("내 차례 결재", "reviews", "hb-reviews", pending);
    let docs = &h["documents"];
    let mut body = String::new();
    for (k, name) in [
        ("Draft", "초안"),
        ("InReview", "결재 중"),
        ("Approved", "승인"),
        ("Rejected", "반려"),
    ] {
        body += &tally(name, &docs[k]);
    }
    s += &card("내가 올린 서류", "records", "hb-mine", body);
    let mut body = String::new();
    for e in rows(&h["events"]) {
        let t = n(&e["start"]);
        let at = if e["all_day"] == true {
            "종일".into()
        } else {
            time(t)
        };
        body += &format!(
            r#"<button class="hb-line" id="hb-event-{t}-{}"><small>{} {at}</small><span>{}</span></button>"#,
            esc(&e["id"]),
            &date(t).to_string()[5..],
            esc(&e["title"])
        );
    }
    if body.is_empty() {
        body = empty("오늘부터 7일간 일정이 없습니다.")
    }
    s += &card(
        "이번 주 일정",
        "calendar",
        "hb-week",
        format!(r#"<div class="hb-week">{body}</div>"#),
    );
    let mut body = String::new();
    for t in rows(&h["tasks"]) {
        let class = if n(&t["days"]) < 0 { "hb-late" } else { "" };
        body += &format!(
            r#"<button class="hb-line {class}" id="hb-item-{}"><span>{}</span><small>{}</small></button>"#,
            esc(&t["id"]),
            esc(&t["title"]),
            esc(&t["due"])
        );
    }
    if body.is_empty() {
        body = empty("미완료 업무가 없습니다.")
    }
    s += &card("내 할 일", "check", "hb-tasks", body);
    if h["weekly"].is_object() {
        s += &card(
            "정기 회의·주간 점검",
            "calendar",
            "hb-weekly",
            weekly::summary(&h["weekly"]),
        );
    }
    let c = &h["council"];
    if c.is_object() {
        s += &card(
            "공동 과제",
            "rooms",
            "hb-c-tab-joint",
            tally("내 의견 대기", &c["mine"]) + &tally("회의 전 과제", &c["joint"]),
        );
        s += &card(
            "외부 보고",
            "calendar",
            "hb-c-tab-report",
            tally("보고·확인 대기", &c["reports"]) + &tally("결과 기한 초과", &c["overdue"]),
        );
        s += &card(
            "결정과 긴급 조치",
            "check",
            "hb-c-tab-decision",
            tally("긴급 동의·표결 중", &c["urgent"])
                + &tally("회의·재논의 요구 성립", &c["requests"]),
        );
    }
    if h["workload"].is_object() {
        s += &format!(
            r#"<section class="glass hb-card wk-card"><button id="hb-load" class="hb-link"><span>{}최근 4주 분담</span>{}</button>{}<div class="wk-caption"><small>직책·부서순 · 업무 조정 참고용</small><button id="hb-rule-6-card">세칙 제6조</button></div></section>"#,
            icon("rooms"),
            icon("chevron"),
            work::chart(&h["workload"], false)
        );
    }
    let mut body = String::new();
    for b in rows(&h["budgets"]) {
        let bar = |key: &str| {
            (100. * n(&b[key]) as f64 / n(&b["allocated"]).max(1) as f64).clamp(0., 100.)
        };
        let money = |key: &str| won(&b[key].to_string());
        body += &format!(
            r#"<div class="hb-line"><span>{0}</span><b>{1}</b></div><svg class="hb-bar" aria-hidden="true"><rect height="7" width="{3}%"/><rect height="7" x="{3}%" width="{2}%"/></svg><small>집행 {4} · 결의 중 {5}</small>"#,
            esc(&b["name"]),
            money("allocated"),
            bar("reserved"),
            bar("spent"),
            money("spent"),
            money("reserved")
        );
    }
    if body.is_empty() {
        body = empty("확정된 예산이 없습니다.")
    }
    s += &card("예산 집행 현황", "finance", "hb-finance", body);
    let e = &h["evidence"];
    if !e.is_null() {
        s += &card(
            "증빙 대기",
            "paper",
            "hb-evidence",
            tally("내일까지 촬영 · 기한 지남 포함", &e["photos"])
                + &tally("원본 확인 대기", &e["originals"]),
        );
    }
    let b = &h["bank"];
    if !b.is_null() {
        let balance = if b["balance"].is_null() {
            "기장 전".into()
        } else {
            won(&b["balance"].to_string())
        };
        s += &card(
            "통장 잔액",
            "finance",
            "",
            format!(
                r#"<strong>{balance}</strong><p>장부 기준 · 마지막 대조 {}</p>"#,
                b["checked"].as_str().unwrap_or("기록 없음")
            ),
        );
        let w = &h["warnings"];
        s += &card(
            "확인할 사항",
            "bell",
            "",
            tally("미정산 선지급", &w["advance"])
                + &tally("결재 3일 이상 무응답", &w["late"])
                + &tally("대행 진행 중", &w["delegations"]),
        );
    }
    s + "</div>"
}

pub fn bucket(t: &Value) -> usize {
    if t["past"] == true {
        3
    } else {
        match n(&t["days"]) {
            ..0 => 0,
            0..7 => 1,
            _ => 2,
        }
    }
}
pub fn tasks(v: &Value) -> String {
    let mut s = String::from(
        r#"<div class="hb-dialog"><div class="row"><small>완료한 일은 24시간 뒤 완료 목록으로 이동합니다.</small><button class="primary" id="hb-new">＋ 할 일 추가</button></div><p id="hb-note" role="alert"></p>"#,
    );
    for (i, label) in ["기한 지남", "이번 주", "이후", "완료"].iter().enumerate() {
        let list = rows(&v["tasks"])
            .iter()
            .filter(|t| bucket(t) == i)
            .collect::<Vec<_>>();
        s += &format!("<h3>{label} · {}</h3>", list.len());
        for t in list {
            let done = t["done"] == true;
            let mark = if done { "✓" } else { "" };
            let disabled = if t["mine"] == true && t["handoff"].is_null() {
                ""
            } else {
                "disabled"
            };
            let class = if done {
                "hb-done"
            } else if i == 0 {
                "hb-late"
            } else {
                ""
            };
            let mut info = format!("{} · 담당 {}", esc(&t["due"]), esc(&t["owner"]));
            if !t["backup"].is_null() {
                info += &format!(" · 부담당 {}", esc(&t["backup"]));
            }
            if !t["weight"].is_null() {
                info += &format!(" · 무게 {}", n(&t["weight"]));
            }
            s += &format!(
                r#"<div class="hb-task {class}"><button id="hb-toggle-{}-{}-{}" role="checkbox" aria-checked="{done}" aria-label="{} 완료" {disabled}>{mark}</button><div><b>{}</b><small>{info}</small></div>"#,
                n(&t["revision"]),
                !done,
                esc(&t["id"]),
                esc(&t["title"]),
                esc(&t["title"])
            );
            if !t["record_id"].is_null() {
                let source = if t["minutes"] == true {
                    "회의록에서 등록"
                } else {
                    "연결 기록"
                };
                s += &format!(
                    r#"<button id="hb-source-{}-{}">{source} · {}</button>"#,
                    esc(&t["record_id"]),
                    esc(&t["id"]),
                    esc(&t["source"])
                );
            }
            s += "</div>";
            s += &work::controls(t, v);
        }
    }
    s + "</div>"
}

pub fn editor(v: &Value, today: &str) -> String {
    let mut options = String::new();
    for p in rows(&v["people"]) {
        options += &format!(
            r#"<option value="{}">{} {}</option>"#,
            esc(&p["id"]),
            esc(&p["name"]),
            esc(&p["department"])
        );
    }
    let backup = if rows(&v["people"]).len() > 1 {
        format!(
            r#"<label>부담당자<select id="hb-backup"><option value="">선택하세요</option>{options}</select></label>"#
        )
    } else {
        String::from("<p>배정할 수 있는 부담당자가 없습니다.</p>")
    };
    format!(
        r#"<div class="hb-dialog"><label>제목<input id="hb-title" maxlength="160" placeholder="무엇을 해야 하나요?"></label>
    <div class="hb-pair"><label>담당자<select id="hb-owner">{options}</select></label>{backup}
    <label>기한<input id="hb-due" type="date" value="{today}"></label>
    <label>일의 무게<select id="hb-weight">{}</select></label></div>
    <label>회의록 또는 서류 연결 · 선택<input id="hb-link" placeholder="공식 기록 제목 검색" maxlength="120"></label>
    <select id="hb-record"><option value="">연결하지 않음</option></select>
    <p id="hb-note" role="alert"></p><button id="hb-cancel">목록</button> <button class="primary" id="hb-add" {}>등록</button></div>"#,
        work::weights(1),
        if rows(&v["people"]).len() < 2 {
            "disabled"
        } else {
            ""
        }
    )
}

pub const KINDS: [(&str, &str); 7] = [
    ("requested", "결재 요청"),
    ("result", "결재 결과"),
    ("mention", "언급"),
    ("deadline", "기한 임박"),
    ("original", "원본 확인"),
    ("delegation", "대행 시작·종료"),
    ("closing", "마감"),
];
pub fn mandatory(k: &str) -> bool {
    matches!(k, "requested" | "delegation")
}
pub fn enabled(p: &Value, k: &str, minute: i64) -> bool {
    if mandatory(k) {
        return true;
    }
    if rows(&p["app"]).iter().any(|v| v == k) {
        return false;
    }
    !quiet(p, minute)
}
pub fn quiet(p: &Value, minute: i64) -> bool {
    if let [a, b] = rows(&p["quiet"]) {
        let (a, b) = (n(a), n(b));
        return if a < b {
            (a..b).contains(&minute)
        } else {
            minute >= a || minute < b
        };
    }
    false
}
pub fn results(items: &[Value]) -> String {
    let mut s = String::new();
    for (kind, label) in [
        ("record", "서류 · 공식 기록"),
        ("decision", "방별 결정"),
        ("file", "파일"),
        ("chat", "대화"),
        ("event", "일정"),
        ("expense", "지출 · 증빙"),
    ] {
        let mut head = false;
        for (i, r) in items.iter().enumerate().filter(|(_, r)| r["kind"] == kind) {
            if !head {
                s += &format!("<h3>{label}</h3>");
                head = true;
            }
            let info = ["department", "name", "number"]
                .iter()
                .filter_map(|k| r[*k].as_str())
                .map(plain)
                .collect::<Vec<_>>()
                .join(" · ");
            s += &format!(
                r#"<button class="item hb-result" id="hb-hit-{i}"><span class="item-text"><b>{}</b><small>{info}</small></span></button>"#,
                esc(&r["title"])
            );
        }
    }
    if s.is_empty() {
        empty("일치하는 항목이 없습니다.")
    } else {
        s
    }
}
pub fn audit_fields(e: &Value) -> [String; 7] {
    let describe = |v: &Value| {
        let values = v
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| {
                let name = match k.as_str() {
                    "done" => "완료",
                    "revision" => "수정 차수",
                    "version" => "버전",
                    "status" => "상태",
                    "amount" => "금액",
                    "round" => "결재 차수",
                    _ => k,
                };
                let val = match v {
                    Value::Bool(true) => "예".into(),
                    Value::Bool(false) => "아니요".into(),
                    Value::String(s) => s.clone(),
                    _ => v.to_string(),
                };
                format!("{name} {val}")
            })
            .collect::<Vec<_>>();
        if values.is_empty() {
            "—".to_owned()
        } else {
            values.join(", ")
        }
    };
    let get = |k: &str| e[k].as_str().unwrap_or("시스템").to_owned();
    [
        get("at"),
        get("name"),
        get("action"),
        get("type"),
        get("target"),
        describe(&e["before"]),
        describe(&e["after"]),
    ]
}
pub fn csv_row(fields: &[String]) -> String {
    fields
        .iter()
        .map(|s| {
            let guard = if s.trim_start().starts_with(['=', '+', '-', '@'])
                || s.starts_with(['\t', '\r', '\n'])
            {
                "'"
            } else {
                ""
            };
            format!("\"{guard}{}\"", s.replace('"', "\"\""))
        })
        .collect::<Vec<_>>()
        .join(",")
        + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn midnight_quiet_hours_keep_mandatory_alerts() {
        let p = json!({"app":["mention"],"quiet":[1320,480]});
        assert!(enabled(&p, "requested", 5) && enabled(&p, "delegation", 1420));
        assert!(!enabled(&p, "result", 1320) && !enabled(&p, "deadline", 479));
        assert!(enabled(&p, "result", 480) && !enabled(&p, "mention", 540));
        assert_eq!(KINDS.len(), 7);
    }
    #[test]
    fn render_tasks_dashboard_and_search() {
        let t = json!({"title":"<안건>","days":-1,"done":true,"mine":true});
        assert_eq!(bucket(&t), 0);
        assert_eq!(bucket(&json!({"past":true,"days":-5})), 3);
        assert_eq!(bucket(&json!({"days":7})), 2);
        let v = json!({"count":0,"tasks":[t],"people":[]});
        assert!(tasks(&v).contains("hb-done"));
        assert!(editor(&v, "2026-05-01").contains("hb-title"));
        assert!(dashboard(&v).contains("&lt;안건&gt;"));
        assert!(results(&[json!({"kind":"chat","title":"<img>"})]).contains("&lt;img&gt;"));
    }
    #[test]
    fn safe_csv_quotes_names_and_preserves_changes() {
        let fields = audit_fields(&json!({"name":" =1,\"A\"","after":{"done":true}}));
        let csv = csv_row(&fields);
        assert!(csv.contains("\"' =1,\"\"A\"\"\""));
        assert!(csv.contains("완료 예"));
    }
}

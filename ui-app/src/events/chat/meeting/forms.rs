use super::*;
use web_sys::HtmlSelectElement;

fn lines(id: &str) -> Vec<String> {
    area(id)
        .value()
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn checked(s: &str) -> bool {
    exists(s) && input(s).checked()
}
fn selected_value(id: &str) -> String {
    by(id).unchecked_into::<HtmlSelectElement>().value()
}
fn submit_button(id: &str, text: &str) -> String {
    format!(
        r#"<footer><button id="mt-dismiss">취소</button><button class="primary" id="{id}">{text}</button></footer>"#
    )
}

pub(super) fn create(s: Scope) {
    let people = DESK.with_borrow(|d| d.data["choices"].clone());
    if rows(&people).len() < 7 {
        modal("참석 인원 확인","<p>이 방에서 회의에 참석할 수 있는 구성원이 7명 미만입니다. 전체 광장이나 구성원이 7명 이상인 프로젝트 방에서 소집하세요.</p>".into());
        return;
    }
    let regular = DESK.with_borrow(|d| esc(&d.data["regular_on"]));
    let mut body = if regular.is_empty() {
        String::new()
    } else {
        format!(
            r#"<label class="mt-regular"><input type="checkbox" id="mt-regular">{regular} 정기 회의</label><p>정기 회의는 전원을 초대합니다. 지난 일, 분담, 기한 초과, 회계, 보고가 먼저 등록됩니다. 새 안건은 최대 15개까지 추가할 수 있습니다.</p>"#
        )
    };
    DESK.with_borrow(|d|{
        let pending=rows(&d.data["pending"]);
        if !pending.is_empty(){
            body+="<h3>자동 상정 · 전원 초대</h3><ol>";
            for title in pending {body+=&format!("<li>{}</li>",esc(title));}
            body+="</ol><p>재논의 안건을 먼저 다룹니다. 고정 안건과 합쳐 20개까지이며 남은 안건은 다음 회의로 넘어갑니다.</p>";
        }
    });
    body.push_str(
        r#"<label>회의 제목<input id="mt-title" maxlength="120" placeholder="예: 체육대회 준비 회의"></label>
        <label>안건 <small>한 줄에 하나씩, 최대 20개</small><textarea id="mt-agenda" rows="3" placeholder="운동장 사용 일정&#10;준비물과 비용"></textarea></label>
        <h3>참석 요청</h3><div class="mt-seats">"#,
    );
    for p in rows(&people) {
        let disabled = if p["id"] == json!(s.user) {
            " disabled"
        } else {
            ""
        };
        body += &format!(
            r#"<label><input id="mt-invite-{}" type="checkbox" checked{disabled}>{}</label>"#,
            esc(&p["id"]),
            esc(&p["name"])
        );
    }
    body += "</div><p>소집자는 참석과 안건 상정에 동의하게 됩니다. 7명 이상이 직접 참석해야 개회할 수 있습니다.</p>";
    body += &submit_button("mt-submit", "회의 소집");
    modal("회의 시작", body);
    focus("mt-title");
}
pub(super) fn submit(s: Scope) {
    let invited = DESK.with_borrow(|d| {
        rows(&d.data["choices"])
            .iter()
            .filter(|p| checked(&format!("mt-invite-{}", raw(&p["id"]))))
            .map(|p| p["id"].clone())
            .collect::<Vec<_>>()
    });
    let agenda = lines("mt-agenda");
    let title = input("mt-title").value();
    let regular = checked("mt-regular");
    let day = DESK.with_borrow(|d| {
        if regular {
            d.data["regular_on"].clone()
        } else {
            Value::Null
        }
    });
    if regular
        && (day.is_null()
            || agenda.len() > 15
            || DESK.with_borrow(|d| rows(&d.data["choices"]).len() != invited.len()))
    {
        error("정기 회의는 해당 주에 전원을 초대해 소집합니다. 추가 안건은 0~15개까지 입력하세요.");
        return;
    }
    let pending = DESK.with_borrow(|d| rows(&d.data["pending"]).len());
    let limit = if regular { 15usize } else { 20 };
    if pending > 0
        && (agenda.len() > limit.saturating_sub(pending)
            || DESK.with_borrow(|d| rows(&d.data["choices"]).len() != invited.len()))
    {
        error("자동 상정 안건이 있으면 전원을 초대하고 전체 안건 수를 확인하세요.");
        return;
    }
    if title.trim().is_empty()
        || (!regular && pending == 0 && agenda.is_empty())
        || agenda.len() > 20
        || invited.len() < 7
    {
        error("제목과 안건 1~20개를 입력하고 7명 이상을 선택하세요.");
        return;
    }
    post(
        s,
        "create",
        json!({"title":title,"agenda":agenda,"invited":invited,"regular_on":day}),
    );
}

fn deadline() -> String {
    let now = js_sys::Date::now() as i64 / 1000;
    let Ok(local) = time::OffsetDateTime::from_unix_timestamp(now + 9 * 3600 + 600) else {
        return String::new();
    };
    format!("{}T{:02}:{:02}", local.date(), local.hour(), local.minute())
}
pub(super) fn vote(m: &Value) {
    let pos = m["position"].as_u64().unwrap_or(1) as usize;
    let mut body = format!(
        r#"<small>안건 {pos}</small>
        <label>표결 종류<select id="mt-rule">
        <option value="general">일반 안건 · 참석자 과반</option>
        <option value="bylaw">세칙 개정 · 6명 이상 찬성</option>
        <option value="charter">헌장 개정 · 8명 이상과 학회장단 모두 찬성 (기명)</option>
        <option value="emergency">긴급 조치 승인 · 6명 이상 찬성</option>
        <option value="duty">직무 조정 · 당사자 제외 9명 중 6명 이상 찬성</option></select></label>
        <label>표결 안건<input id="mt-question" maxlength="120" value="{}"></label>
        <label>선택지 <small>한 줄에 하나씩, 2~8개</small><textarea id="mt-options" rows="3">찬성
반대
기권</textarea></label>
        <div class="mt-pair"><label>방식<select id="mt-mode"><option value="named">기명</option><option value="secret">무기명</option></select></label>
        <label>마감 시각 · 한국 시간<input id="mt-until" type="datetime-local" value="{}"></label></div>
        <details><summary>표결 제외자 · 직무 조정은 당사자 한 명 선택</summary><div class="mt-seats">"#,
        esc(&m["agenda"][pos - 1]),
        deadline()
    );
    for p in rows(&m["members"]).iter().filter(|p| p["attended"] == true) {
        body += &format!(
            r#"<label><input id="mt-exclude-{}" type="checkbox">{}</label>"#,
            esc(&p["id"]),
            esc(&p["name"])
        );
    }
    body += "</div></details><p>기명은 마감 후 개인별 선택을 공개합니다. 무기명은 선택지별 합계만 공개합니다.</p>";
    body += &submit_button("mt-launch", "표결 열기");
    modal("표결 설정", body);
    if m["linked"].is_object() {
        let link = &m["linked"];
        let rule = by("mt-rule").unchecked_into::<HtmlSelectElement>();
        rule.set_value(raw(&link["rule"]));
        rule.set_disabled(true);
        input("mt-question").set_read_only(true);
        area("mt-options").set_value(
            &rows(&link["options"])
                .iter()
                .map(raw)
                .collect::<Vec<_>>()
                .join("\n"),
        );
        area("mt-options").set_read_only(true);
    }
}
pub(super) fn launch(s: Scope, m: &Value) {
    let excluded = rows(&m["members"])
        .iter()
        .filter(|p| checked(&format!("mt-exclude-{}", raw(&p["id"]))))
        .map(|p| p["id"].clone())
        .collect::<Vec<_>>();
    let title = input("mt-question").value();
    let options = lines("mt-options");
    let rule = selected_value("mt-rule");
    let secret = selected_value("mt-mode") == "secret";
    if rule == "charter" && secret {
        error("학회장단 두 명의 찬성을 확인하려면 기명 방식을 선택하세요.");
        return;
    }
    if rule == "duty" && excluded.len() != 1 {
        error("직무 조정 당사자 한 명을 표결 제외자로 선택하세요.");
        return;
    }
    if rule != "general" && options != ["찬성", "반대"] && options != ["찬성", "반대", "기권"]
    {
        error("특별 표결은 찬성, 반대 순으로 입력하고 필요하면 기권을 추가하세요.");
        return;
    }
    let deadline = js_sys::Date::parse(&format!("{}+09:00", input("mt-until").value()));
    if rule == "emergency" && deadline > js_sys::Date::now() + 72. * 3600000. {
        error("긴급 조치 승인 표결은 72시간 이내에 마감하세요.");
        return;
    }
    if !deadline.is_finite()
        || deadline <= js_sys::Date::now()
        || title.trim().is_empty()
        || !(2..=8).contains(&options.len())
    {
        error("표결 제목과 선택지 2~8개, 현재 이후의 마감 시각을 입력하세요.");
        return;
    }
    post(
        s,
        "votes",
        json!({"title":title,"options":options,"rule":rule,"secret":secret,"deadline":(deadline/1000.)as i64,"excluded":excluded}),
    );
}

fn task_row(m: &Value, i: usize, t: &Value) -> String {
    let options = |key: &str, title: &str| {
        let mut s = format!(r#"<option value="">{title} 선택</option>"#);
        for p in rows(&m["members"]).iter().filter(|p| p["attended"] == true) {
            let selected = if t[key] == p["id"] { " selected" } else { "" };
            s += &format!(
                r#"<option value="{}"{selected}>{}</option>"#,
                esc(&p["id"]),
                esc(&p["name"])
            );
        }
        s
    };
    format!(
        r#"<div id="mt-task-{i}" class="mt-task"><input aria-label="할 일" placeholder="할 일" maxlength="160" id="mt-work-{i}" value="{}">
    <label>담당자<select id="mt-owner-{i}">{}</select></label><label>부담당자<select id="mt-backup-{i}">{}</select></label>
    <label>일의 무게<select id="mt-weight-{i}">{}</select></label><label>기한<input id="mt-due-{i}" type="date" value="{}"></label>
    <button id="mt-drop-{i}" aria-label="할 일 제외">×</button></div>"#,
        esc(&t["title"]),
        options("owner", "담당자"),
        options("backup", "부담당자"),
        crate::hub::work::weights(t["weight"].as_i64().unwrap_or(1)),
        esc(&t["due"])
    )
}
pub(super) fn add_task(m: &Value) {
    insert_task(m, &Value::Null);
}
pub(super) fn insert_task(m: &Value, task: &Value) -> bool {
    let Some(i) = (0..40).find(|i| !exists(&format!("mt-task-{i}"))) else {
        error("할 일은 최대 40개까지 추가할 수 있습니다.");
        return false;
    };
    if by("mt-tasks")
        .insert_adjacent_html("beforeend", &task_row(m, i, task))
        .is_err()
    {
        return false;
    }
    focus(&format!("mt-work-{i}"));
    true
}
pub(super) fn edit(m: &Value) {
    let revising = m["phase"] == "review";
    let mut html = format!(
        "<h3>{}</h3><small>종료 {} · 게시 목표 {}</small>",
        esc(&m["title"]),
        esc(&m["ended"]),
        esc(&m["post_by"])
    );
    if revising {
        html += "<p>수정본을 게시하면 기존 확인이 초기화되고 참석자 전원이 다시 확인합니다.</p>";
    } else if m["phase"] == "draft" && m["host"] == true && m["attending"] == true {
        html += r#"<section class="mt-ai"><b>AI 회의록 초안</b><small>선택 사항</small><p>안건, 발언과 마감된 표결 결과를 외부 AI에 보냅니다. 개인별 투표 선택은 제외됩니다. 민감한 발언이 있으면 직접 작성하세요.</p><div id="mt-ai-body" aria-live="polite"></div></section>"#;
    }
    for (i, agenda) in rows(&m["agenda"]).iter().enumerate() {
        let n = &m["minutes"]["notes"][i];
        if let Some(brief) = rows(&m["briefing"]).get(i) {
            html += &format!("<p>{}</p>", esc(brief));
        }
        html += &format!(
            r#"<section class="mt-note"><b>{}. {}</b><label>논의 요지<textarea id="mt-note-{i}" rows="2" maxlength="2000">{}</textarea></label><label>결정 사항<textarea id="mt-decision-{i}" rows="2" maxlength="1000">{}</textarea></label></section>"#,
            i + 1,
            esc(agenda),
            esc(&n["discussion"]),
            esc(&n["decision"])
        );
        for p in rows(&m["polls"]).iter().filter(|p| p["position"] == i + 1) {
            html += &view::poll(p, m, false);
        }
    }
    html += r#"<h3>할 일</h3><div id="mt-tasks">"#;
    for (i, t) in rows(&m["minutes"]["tasks"]).iter().enumerate() {
        html += &task_row(m, i, t);
    }
    html += r#"</div><button id="mt-add-task">＋ 할 일 추가</button><p>확정 시 전체 구성원에게 회의록이 공개됩니다. 대화 원문과 첨부파일은 공유되지 않습니다.</p>"#;
    html += &submit_button("mt-post", "참석자에게 게시");
    modal("회의록 작성", html);
    if exists("mt-ai-body")
        && let Some(s) = scope()
    {
        draft::start(s);
    }
}
pub(super) fn publish(s: Scope, m: &Value) {
    let mut notes = vec![];
    for i in 0..rows(&m["agenda"]).len() {
        let discussion = area(&format!("mt-note-{i}")).value();
        let decision = area(&format!("mt-decision-{i}")).value();
        if discussion.trim().is_empty() || decision.trim().is_empty() {
            error("모든 안건의 논의 요지와 결정 사항을 적어 주세요.");
            return;
        }
        notes.push(json!({"discussion":discussion.trim(),"decision":decision.trim()}));
    }
    let mut tasks = vec![];
    for i in 0..40 {
        let id = format!("mt-task-{i}");
        if !exists(&id) || by(&id).hidden() {
            continue;
        }
        let title = input(&format!("mt-work-{i}")).value();
        let owner = selected_value(&format!("mt-owner-{i}"));
        let due = input(&format!("mt-due-{i}")).value();
        let backup = selected_value(&format!("mt-backup-{i}"));
        let weight = selected_value(&format!("mt-weight-{i}"))
            .parse::<i16>()
            .ok();
        if title.trim().is_empty()
            || owner.is_empty()
            || backup.is_empty()
            || owner == backup
            || due.is_empty()
            || weight.is_none()
        {
            error("할 일과 기한, 무게를 입력하고 서로 다른 담당자와 부담당자를 선택하세요.");
            return;
        }
        tasks.push(
            json!({"title":title.trim(),"owner":owner,"backup":backup,"weight":weight,"due":due}),
        );
    }
    post(s, "minutes", json!({"notes":notes,"tasks":tasks}));
}

use super::*;
use crate::assistant as ui;
use crate::view::plain;
use web_sys::{HtmlSelectElement, HtmlTextAreaElement};

#[derive(Clone, Default, PartialEq)]
struct Screen {
    page: usize,
    tab: usize,
    term: Option<TermId>,
    rooms: Vec<(String, String)>,
    fixed: Option<String>,
    accounting: Option<(Value, String)>,
}

#[derive(Default)]
struct Panel {
    screen: Screen,
    usage: Value,
    turns: Vec<(String, Value)>,
    tool: Option<&'static str>,
    quick: bool,
    local_ready: bool,
    sending: bool,
}
thread_local! {
    static PANEL:RefCell<Panel>=RefCell::new(Panel::default());
    static EPOCH:Cell<u32>=const{Cell::new(0)};
}

fn next() -> u32 {
    let id = EPOCH.get().wrapping_add(1);
    EPOCH.set(id);
    id
}
fn current(id: u32) -> bool {
    EPOCH.get() == id && !by("ai-dock").hidden()
}
fn select(id: &str) -> HtmlSelectElement {
    by(id).unchecked_into()
}
fn question() -> HtmlTextAreaElement {
    by("ai-question").unchecked_into()
}
fn args(request: Value) -> Value {
    let term = PANEL.with_borrow(|p| p.screen.term);
    let room = select("ai-room").value();
    json!({"request":request,"termId":term,"roomId":(!room.is_empty()).then_some(room)})
}
fn stop() {
    if PANEL.with_borrow(|p| p.sending) {
        let payload = args(json!({"action":"cancel","id":EPOCH.get()}));
        spawn_local(async move {
            let _ = api::call("ai_panel", payload).await;
        });
    }
    next();
    PANEL.with_borrow_mut(|p| p.sending = false);
}
pub(super) fn close() {
    stop();
    visible("ai-dock", false);
    label("ai-dock", "");
    attr("ai-open", "aria-expanded", "false");
    class("space", "ai-wide", false);
    class("space", "ai-on", false);
    PANEL.with_borrow_mut(|p| {
        let screen = std::mem::take(&mut p.screen);
        *p = Panel {
            screen,
            ..Default::default()
        };
    });
}
pub(super) fn reset() {
    close();
    visible("ai-open", false);
    visible("toggle-panel", true);
    PANEL.set(Panel::default());
}
pub(super) fn sync(v: &View) {
    if !v.account.allows(5) {
        reset();
        return;
    }
    let live = v.account.live();
    let rooms = live
        .map(|a| {
            a.space
                .rooms
                .iter()
                .map(|r| (r.id.to_string(), r.name.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let fixed = if v.page == 2 {
        rooms.get(v.sub).map(|r| r.0.clone())
    } else {
        None
    };
    let accounting = live.and_then(|l| {
        if v.page != 4 || l.bank.is_some() || l.opening.is_some() || l.closing.is_some() {
            return None;
        }
        if let Some(ledger) = &l.ledger {
            let entry = ledger.selected_row()?;
            return Some((json!({"kind":"ledger","id":entry.id}), entry.ai_label()));
        }
        let b = &l.budgets;
        if b.form.is_some() {
            return None;
        }
        let line = b.period()?.lines.get(b.selected?)?;
        Some((json!({"kind":"budget","id":line.id}), b.selected_label()?))
    });
    let screen = Screen {
        accounting,
        page: v.page,
        tab: v.tab,
        term: live.map(|a| a.space.profile.member.term_id),
        rooms,
        fixed,
    };
    visible("ai-open", v.page != 5);
    visible("toggle-panel", v.page != 5);
    if PANEL.with_borrow(|p| p.screen != screen) {
        close();
        PANEL.with_borrow_mut(|p| p.screen = screen);
    }
    if v.page == 5 && by("ai-dock").hidden() {
        open();
    }
}
fn open() {
    let screen = PANEL.with_borrow(|p| p.screen.clone());
    let wide = screen.page == 5;
    let demo = screen.term.is_none();
    by("ai-dock").set_inner_html(&ui::shell(
        screen.page,
        screen.tab,
        &screen.rooms,
        screen.fixed.as_deref(),
        demo,
    ));
    visible("ai-dock", true);
    if screen.page == 4
        && screen
            .accounting
            .as_ref()
            .is_some_and(|(s, _)| s["kind"] == "ledger")
    {
        label("ai-budget", "이 전표 설명");
    }
    class("space", "ai-on", true);
    class("space", "ai-wide", wide);
    attr("ai-open", "aria-expanded", "true");
    history();
    if demo {
        label(
            "ai-route",
            "체험 모드에서는 예시 자료와 질문을 전송하지 않습니다.",
        );
        for id in [
            "ai-send",
            #[cfg(not(feature = "mobile"))]
            "ai-quick",
            "ai-question",
            "ai-provider",
            "ai-refresh",
        ] {
            attr(id, "disabled", "");
        }
        visible("ai-tools", false);
    } else {
        refresh();
    }
}
fn history() {
    let h = by("ai-history");
    PANEL.with_borrow(|p|{
        if p.turns.is_empty(){
            let note=if !select("ai-room").value().is_empty() {
                "최근 대화 8건과 공식 기록 3건, 파일 2건까지 참고합니다. 다른 방으로 바꾸면 이 대화는 지워집니다."
            }else if p.screen.accounting.is_some(){
                "아래 설명 버튼을 누르면 선택한 항목의 금액을 원본과 대조합니다. 금액을 누르면 최신 값을 다시 확인할 수 있습니다."
            }else if p.screen.term.is_some(){
                "방을 고르면 최근 대화와 공식 기록, 파일을 함께 참고합니다. 질문마다 선택한 자료만 새로 확인합니다."
            }else{
                "업무 계정으로 로그인하면 참여 중인 방의 자료를 참고해 질문할 수 있습니다."
            };
            h.set_inner_html(&format!(r#"<div class="ai-empty">{}<h3>무엇을 도와드릴까요?</h3><p>{note}</p></div>"#,icon("ai")));
        } else {
            let html:String=p.turns.iter().enumerate().map(|(i,(q,r))|ui::message(i,q,r)).collect();
            h.set_inner_html(&html);
        }
    });
    if PANEL.with_borrow(|p| p.turns.last().is_some_and(|(_, v)| v["lookup"] == true)) {
        if let Some(last) = h.last_element_child() {
            last.scroll_into_view();
        }
    } else {
        h.set_scroll_top(h.scroll_height());
    }
}
fn error(e: &str) {
    match e {
        "SESSION_EXPIRED" => expired(),
        "ACCESS_REVOKED" => {
            let term = PANEL.with_borrow(|p| p.screen.term);
            reset();
            if let Some(term) = term {
                reload(term, false);
            }
        }
        _ => label("ai-status", e),
    }
}
fn models(usage: Value) {
    let sel = select("ai-provider");
    let prior = sel.value();
    let mut html = String::new();
    if let Some(models) = usage["models"].as_array() {
        for row in models {
            let Some(key @ ("openai" | "anthropic" | "google")) = row["provider"].as_str() else {
                continue;
            };
            html += &format!(
                r#"<option value="{key}" {}>{} · {}</option>"#,
                if prior == key { "selected" } else { "" },
                ui::name(key),
                plain(row["model"].as_str().unwrap_or_default())
            );
        }
    }
    if html.is_empty() {
        html += r#"<option value="">클라우드 사용 불가</option>"#;
    }
    sel.set_inner_html(&html);
    by("ai-meter").set_inner_html(&ui::meter(&usage));
    PANEL.with_borrow_mut(|p| p.usage = usage);
}
fn finding(p: &Panel) -> bool {
    p.tool == Some("find_rule") || (p.tool.is_none() && question().value().contains("규율"))
}
fn local(p: &Panel) -> bool {
    if cfg!(feature = "mobile") {
        return false;
    }
    match p.tool {
        Some("summarize" | "proofread") => true,
        Some(_) => false,
        None => p.quick,
    }
}
fn update() {
    PANEL.with_borrow(|p| {
        let find=finding(p);
        let is_local = find || local(p);
        let usage = &p.usage;
        let provider = select("ai-provider").value();
        let allowed = !cfg!(feature="mobile") && usage["local_ai"] == true;
        let selected = !select("ai-room").value().is_empty();
        let limit = ["personal", "organisation"]
            .iter()
            .any(|k| usage[*k]["remaining_won"] == 0);
        let (tip, can) = if find {
            if core_types::rules::search::needs_interpretation(&question().value()) {
                ("규율 원문만 찾습니다. 적용 여부는 별도로 해석을 요청하세요.",true)
            } else if allowed && p.local_ready {
                ("이 PC에서 규율 조항만 찾아 요약합니다. 방 자료는 사용하지 않습니다.",true)
            } else {
                ("자체 AI 요약 없이 규율 원문만 검색합니다.",true)
            }
        }else if usage.is_null() {
            ("모델과 사용 권한을 확인한 후 질문할 수 있습니다.", false)
        } else if is_local && !cfg!(feature="mobile") {
            if !by("shell").class_list().contains("local-ai") {
                ("이 앱에서는 자체 AI를 사용할 수 없습니다.", false)
            } else if !allowed {
                ("내 설정에서 자체 AI 사용을 켜고 저장하세요.", false)
            } else if !p.local_ready {
                (
                    "이 PC의 모델 설정에서 Ollama를 설치하고 모델을 받은 뒤 새로고침하세요.",
                    false,
                )
            } else if !selected && p.tool == Some("summarize") {
                ("요약할 방을 선택하세요.", false)
            } else if p.tool == Some("proofread") {
                ("자체 AI가 입력한 문장만 다듬습니다.", true)
            } else if p.tool == Some("summarize") {
                ("자체 AI가 최근 대화 8건까지 요약합니다.", true)
            } else {
                ("자체 AI가 이 PC에서 답합니다.", true)
            }
        } else if provider.is_empty() && cfg!(feature="mobile") {
            ("클라우드 모델을 사용할 수 없습니다.",false)
        } else if provider.is_empty() {
            (
                "클라우드 모델을 사용할 수 없습니다. 자체 AI는 직접 선택할 수 있습니다.",
                false,
            )
        } else if limit {
            ("이번 달 클라우드 한도에 도달했습니다.", false)
        } else if p.tool==Some("interpret_rules"){
            if selected {("규정 해석은 방 선택을 해제한 뒤 요청하세요.",false)}
            else{("질문과 관련 조항을 외부 AI에 보냅니다. 개인정보는 지우고 질문하세요.",true)}
        } else if p.tool==Some("assess_budget_fit") {
            if selected {("회계 자료를 확인하려면 방 선택을 해제하세요.",false)}
            else if p.screen.accounting.as_ref().is_some_and(|(s,_)|s["kind"]=="ledger"){
                ("질문과 전표의 수입액·지출액·잔액을 선택한 외부 AI에 보냅니다.",true)
            }else{
                ("질문과 학기·부서·항목명, 예산액·집행액·예약액·잔액을 선택한 외부 AI에 보냅니다.",true)
            }
        } else if selected {
            (
                "질문과 이 방의 발췌 자료를 선택한 외부 AI에 보냅니다.",
                true,
            )
        } else {
            ("입력한 내용만 선택한 외부 AI에 보냅니다.", true)
        };
        label("ai-route", tip);
        class("ai-route", "ai-hint", is_local && !can);
        visible("ai-stop", p.sending);
        visible("ai-send", !p.sending);
        visible("ai-cancel-tool", p.tool.is_some());
        #[cfg(not(feature="mobile"))]
        attr(
            "ai-quick",
            "aria-pressed",
            if is_local && !find { "true" } else { "false" },
        );
        select("ai-provider").set_disabled(is_local || p.sending || provider.is_empty());
        select("ai-room").set_disabled(p.screen.page == 2 || p.sending);
        question().set_disabled(p.sending);
        question().set_read_only(p.tool == Some("summarize"));
        by("ai-send")
            .unchecked_into::<web_sys::HtmlButtonElement>()
            .set_disabled(!can);
        for (id, task) in [
            ("ai-summary", "summarize"),
            ("ai-find","find_rule"),
            ("ai-proof", "proofread"),
            ("ai-budget", "assess_budget_fit"),
            ("ai-review", "review_document"),
            ("ai-interpret","interpret_rules"),
        ] {
            if document().get_element_by_id(id).is_some() {
                attr(
                    id,
                    "aria-pressed",
                    if p.tool == Some(task) || (task=="find_rule" && find) {
                        "true"
                    } else {
                        "false"
                    },
                );
            }
        }
    });
}
pub(in crate::events) fn refresh() {
    if by("ai-dock").hidden() || PANEL.with_borrow(|p| p.sending || p.screen.term.is_none()) {
        return;
    }
    let id = next();
    let request = args(json!({"action":"usage"}));
    label("ai-status", "모델과 사용량을 확인하고 있습니다.");
    PANEL.with_borrow_mut(|p| {
        p.usage = Value::Null;
        p.local_ready = false;
    });
    by("ai-send")
        .unchecked_into::<web_sys::HtmlButtonElement>()
        .set_disabled(true);
    spawn_local(async move {
        let result = api::call("ai_panel", request).await;
        if !current(id) {
            return;
        }
        match result {
            Ok(u) => {
                let inspect = !cfg!(feature = "mobile")
                    && u["local_ai"] == true
                    && by("shell").class_list().contains("local-ai");
                models(u);
                label("ai-status", "");
                update();
                if inspect {
                    let ready = api::call("local_ai", json!({"request":{"action":"status"}}))
                        .await
                        .is_ok_and(|s| s["state"] == "ready");
                    if !current(id) {
                        return;
                    }
                    PANEL.with_borrow_mut(|p| p.local_ready = ready);
                    update();
                }
            }
            Err(e) => {
                models(Value::Null);
                update();
                error(&e);
            }
        }
    });
}

fn send() {
    if PANEL.with_borrow(|p| p.sending || p.screen.term.is_none())
        || by("ai-send")
            .unchecked_into::<web_sys::HtmlButtonElement>()
            .disabled()
    {
        return;
    }
    let q = question().value().trim().to_owned();
    if q.is_empty() {
        label("ai-status", "질문이나 검토할 내용을 입력하세요.");
        focus("ai-question");
        return;
    }
    if q.len() > 2048 {
        label("ai-status", "질문을 조금 줄여 주세요.");
        return;
    }
    let id = next();
    let (task, provider) = PANEL.with_borrow_mut(|p| {
        p.sending = true;
        if finding(p) {
            ("find_rule", String::new())
        } else if local(p) {
            (p.tool.unwrap_or("quick_answer"), "ollama".to_owned())
        } else {
            (p.tool.unwrap_or("chat"), select("ai-provider").value())
        }
    });
    let payload = if task == "assess_budget_fit" {
        let Some((source, _)) = PANEL.with_borrow(|p| p.screen.accounting.clone()) else {
            PANEL.with_borrow_mut(|p| p.sending = false);
            label("ai-status", "회계 항목을 다시 선택하세요.");
            return;
        };
        args(json!({"action":"finance","id":id,"question":q,"source":source,"provider":provider}))
    } else {
        args(json!({"action":"ask","id":id,"question":q,"task":task,"provider":provider}))
    };
    label("ai-status", "답변을 준비하고 있습니다.");
    update();
    spawn_local(async move {
        let response = if task == "find_rule" {
            let (term, allow) = PANEL
                .with_borrow(|p| (p.screen.term, p.usage["local_ai"] == true && p.local_ready));
            let Some(term) = term else { return };
            rules::lookup::ask(term, id, &q, allow).await
        } else {
            api::call("ai_panel", payload).await
        };
        if !current(id) {
            return;
        }
        PANEL.with_borrow_mut(|p| p.sending = false);
        match response {
            Ok(reply) => {
                if task != "find_rule" {
                    models(reply["usage"].clone());
                }
                PANEL.with_borrow_mut(|p| {
                    if p.turns.len() >= 8 {
                        p.turns.remove(0);
                    }
                    p.turns.push((q, reply));
                    if task == "find_rule" {
                        p.tool = Some("find_rule");
                    } else if p.tool != Some("interpret_rules") {
                        p.tool = None;
                    }
                });
                history();
                label("ai-status", "");
                question().set_value("");
                update();
                focus("ai-question");
            }
            Err(e) => {
                update();
                error(&e);
            }
        }
    });
}
fn tool(id: &str) {
    let text = question().value();
    let (task, message) = match id {
        "ai-find" => ("find_rule", text),
        "ai-summary" => (
            "summarize",
            "최근 대화의 핵심을 두 문장으로 요약해 주세요.".to_owned(),
        ),
        "ai-review" | "ai-proof" => {
            let s = if text.trim().is_empty() {
                document()
                    .get_element_by_id("review-body")
                    .and_then(|el| el.dyn_into::<HtmlTextAreaElement>().ok())
                    .map(|v| v.value())
                    .unwrap_or_default()
            } else {
                text
            };
            if s.len() > 2048 {
                label(
                    "ai-status",
                    "전체 본문이 깁니다. 검토할 부분만 입력해 주세요.",
                );
                return;
            }
            if id == "ai-review" {
                ("review_document", s)
            } else {
                ("proofread", s)
            }
        }
        "ai-interpret" => {
            if !select("ai-room").value().is_empty() {
                label("ai-status", "규정 해석은 방 선택을 해제한 뒤 요청하세요.");
                return;
            }
            let prompt = if text.trim().is_empty() && document().get_element_by_id("ru-q").is_some()
            {
                input("ru-q").value()
            } else {
                text
            };
            ("interpret_rules", prompt)
        }
        "ai-budget" => {
            if !select("ai-room").value().is_empty() {
                label("ai-status", "회계 설명을 요청하려면 방 선택을 해제하세요.");
                return;
            }
            let Some((source, row)) = PANEL.with_borrow(|p| p.screen.accounting.clone()) else {
                label("ai-status", "예산 항목이나 장부 전표를 먼저 선택하세요.");
                return;
            };
            let message = if source["kind"] == "ledger" {
                "선택한 전표의 수입액, 지출액과 전표 잔액을 인용하고 의미를 설명해 주세요.".into()
            } else {
                format!("‘{row}’의 예산액과 잔액을 인용하고 집행 시 확인할 점을 설명해 주세요.")
            };
            ("assess_budget_fit", message)
        }
        _ => return,
    };
    if !question().value().trim().is_empty() && message.trim() != question().value().trim() {
        label("ai-status", "입력 중인 질문을 먼저 보내거나 비워 주세요.");
        return;
    }
    PANEL.with_borrow_mut(|p| p.tool = Some(task));
    question().set_value(&message);
    label(
        "ai-status",
        match task {
            "review_document" => "검토할 본문을 확인한 뒤 보내세요. AI 의견만 제공됩니다.",
            "proofread" => "다듬을 문장을 확인한 뒤 보내세요.",
            "find_rule" => "예를 들어 ‘외부 보고는 몇 명이 해야 하지?’",
            "interpret_rules" => {
                "상황과 핵심어를 적으세요. 예를 들어 ‘긴급 조치는 언제 승인받아야 하나요?’"
            }
            _ => "보내기를 누르면 시작합니다.",
        },
    );
    update();
    focus("ai-question");
}
fn figure(index: &str) {
    let Some((i, j)) = index.split_once('-') else {
        return;
    };
    let (Ok(i), Ok(j)) = (i.parse::<usize>(), j.parse::<usize>()) else {
        return;
    };
    let Some(sheet) = PANEL.with_borrow(|p| {
        let sheet = &p.turns.get(i)?.1["sheet"];
        sheet["figures"].get(j)?;
        Some(sheet.clone())
    }) else {
        return;
    };
    let epoch = EPOCH.get();
    let payload = args(json!({"action":"figures","source":sheet["source"]}));
    label("ai-status", "현재 회계 자료를 확인하고 있습니다.");
    spawn_local(async move {
        let response = api::call("ai_panel", payload).await;
        if !current(epoch)
            || !PANEL.with_borrow(|p| p.turns.get(i).is_some_and(|(_, r)| r["sheet"] == sheet))
        {
            return;
        }
        match response {
            Ok(fresh) if fresh["source"] == sheet["source"] => {
                let changed = fresh != sheet;
                if changed {
                    PANEL.with_borrow_mut(|p| p.turns.retain(|(_, r)| r["sheet"] != sheet));
                    history();
                }
                label(
                    "ai-status",
                    if changed {
                        "원본이 바뀌어 이전 답변을 숨겼습니다. 다시 질문하세요."
                    } else {
                        ""
                    },
                );
                popup("회계 원본 확인", ui::original(&fresh, j, changed));
            }
            Ok(_) => error("회계 원본을 확인할 수 없습니다."),
            Err(e) => error(&e),
        }
    });
}
fn source(index: &str) {
    let Some((i, j)) = index.split_once('-') else {
        return;
    };
    let Some(row) = PANEL.with_borrow(|p| {
        let r = &p.turns.get(i.parse::<usize>().ok()?)?.1;
        let mut item = r["sources"].get(j.parse::<usize>().ok()?)?.clone();
        item["room_id"] = json!(select("ai-room").value());
        Some(item)
    }) else {
        return;
    };
    if matches!(row["kind"].as_str(), Some("chat" | "record" | "file")) {
        if PANEL.with_borrow(|p| p.screen.page != 5) {
            close();
        }
        hub::open_source(&row);
    }
}
pub(super) fn interpret(q: String) {
    if PANEL.with_borrow(|p| p.sending) {
        return;
    }
    if by("ai-dock").hidden() {
        if by("ai-open").hidden() {
            return;
        }
        open();
    }
    if !question().value().trim().is_empty() && question().value().trim() != q.trim() {
        label("ai-status", "입력 중인 질문을 먼저 보내거나 비워 주세요.");
        return;
    }
    if PANEL.with_borrow(|p| p.screen.fixed.is_some()) {
        navigate(5, None);
        if by("ai-dock").hidden() || PANEL.with_borrow(|p| p.screen.page != 5) {
            return;
        }
    }
    if !select("ai-room").value().is_empty() {
        select("ai-room").set_value("");
        PANEL.with_borrow_mut(|p| p.turns.clear());
        history();
        refresh();
    }
    question().set_value(q.trim());
    tool("ai-interpret");
}
fn rule_view(ids: &str) {
    let Some((i, j)) = ids.split_once('-') else {
        return;
    };
    let Some((key, version)) = PANEL.with_borrow(|p| {
        let reply = &p.turns.get(i.parse::<usize>().ok()?)?.1;
        let row = reply["articles"].get(j.parse::<usize>().ok()?)?;
        Some((row["key"].as_str()?.to_owned(), reply["edition"].as_u64()?))
    }) else {
        return;
    };
    rules::lookup::open(&key, Some(version));
}
pub(super) fn handle(id: &str) -> bool {
    if id == "ru-interpret" {
        if !by("ai-open").hidden() && !PANEL.with_borrow(|p| p.sending) {
            if by("ai-dock").hidden() {
                open();
            }
            tool("ai-interpret");
        }
        return true;
    }
    if !id.starts_with("ai-") {
        return false;
    }
    if id == "ai-open" {
        if !by("ai-open").hidden() {
            if by("ai-dock").hidden() {
                open();
                focus("ai-question");
            } else {
                close();
            }
        }
        return true;
    }
    if by("ai-dock").hidden() {
        return true;
    }
    match id {
        "ai-close" => close(),
        "ai-stop" => {
            stop();
            update();
            label("ai-status", "답변 생성을 중단했습니다.");
        }
        "ai-clear" => {
            stop();
            PANEL.with_borrow_mut(|p| {
                p.turns.clear();
                p.tool = None;
            });
            question().set_value("");
            history();
            refresh();
        }
        _ if PANEL.with_borrow(|p| p.sending || p.screen.term.is_none()) => {}
        "ai-refresh" => refresh(),
        "ai-review" if reviews::active() => {
            if question().value().trim().is_empty() {
                reviews::open_checks();
            } else {
                label("ai-status", "입력 중인 질문을 먼저 보내거나 비워 주세요.");
            }
        }
        "ai-quick" | "ai-cancel-tool" => {
            PANEL.with_borrow_mut(|p| {
                if id == "ai-quick" {
                    p.quick = !local(p);
                }
                p.tool = None;
            });
            label("ai-status", "");
            update();
        }
        "ai-send" => send(),
        _ if id.starts_with("ai-rule-view-") => rule_view(&id["ai-rule-view-".len()..]),
        _ if id.starts_with("ai-rule-cloud-") => {
            let q = PANEL.with_borrow(|p| {
                p.turns
                    .get(id["ai-rule-cloud-".len()..].parse::<usize>().ok()?)
                    .map(|(q, _)| q.clone())
            });
            if let Some(q) = q {
                interpret(q);
            }
        }
        _ if id.starts_with("ai-figure-") => figure(&id[10..]),
        _ if id.starts_with("ai-source-") => source(&id[10..]),
        _ => tool(id),
    }
    true
}
pub(super) fn keyboard(key: &KeyboardEvent) -> bool {
    if by("ai-dock").hidden() {
        return false;
    }
    if key.key() == "Escape" && !by("ai-open").hidden() {
        close();
        focus("ai-open");
    } else if document()
        .active_element()
        .is_some_and(|el| el.id() == "ai-question")
    {
        if key.key() == "Enter" && (key.ctrl_key() || key.meta_key()) {
            if !key.repeat() {
                send();
            }
        } else {
            return !(key.ctrl_key() || key.meta_key());
        }
    } else {
        return false;
    }
    key.prevent_default();
    true
}
pub(super) fn bind(doc: &web_sys::Document) {
    listen(doc, "input", |e| {
        if target(&e).is_some_and(|el| el.id() == "ai-question")
            && !by("ai-dock").hidden()
            && PANEL.with_borrow(|p| p.screen.term.is_some())
        {
            update();
        }
    });
    listen(doc, "change", |e| {
        let Some(el) = target(&e) else {
            return;
        };
        if by("ai-dock").hidden() {
            return;
        }
        match el.id().as_str() {
            "ai-room" => {
                stop();
                PANEL.with_borrow_mut(|p| {
                    p.turns.clear();
                    p.tool = None;
                });
                question().set_value("");
                history();
                refresh();
            }
            "ai-provider" => update(),
            _ => {}
        }
    });
}

use super::*;
use ui::council as panel;

fn fetch(tab: &str, room: Value, id: Value, source: Value) {
    let Some(t) = term() else {
        return;
    };
    let tab = tab.to_owned();
    let n = next();
    popup(
        "학생회 활동",
        r#"<div class="hb-dialog"><p id="hb-note">기록을 확인하고 있습니다…</p></div>"#.into(),
    );
    spawn_local(async move {
        let res = call(t, json!({"action":"council"})).await;
        if n != DIALOG.get() || !dialog().open() {
            return;
        }
        let mut d = match res {
            Ok(d) => d,
            Err(e) => {
                error(&e);
                return;
            }
        };
        d["room"] = room;
        d["source"] = source;
        d["tab"] = json!(tab);
        if !id.is_null() {
            let Some(i) = rows(&d["items"]).iter().position(|p| p["id"] == id) else {
                label("hb-note", "현재 열람할 수 없는 기록입니다.");
                return;
            };
            d["tab"] = d["items"][i]["kind"].clone();
            if d["tab"] == "decision" {
                d["room"] = d["items"][i]["room"].clone();
            }
            d["index"] = json!(i);
            show(&d, i);
        } else if d["source"].is_object() {
            editor(&d, false);
        } else {
            list(&d);
        }
        ASSIGN.set(d);
    });
}
pub(in super::super) fn message(source: Value) {
    fetch("decision", source["room"].clone(), Value::Null, source)
}
pub(super) fn open_item(id: Value) {
    fetch("", Value::Null, id, Value::Null);
}
fn show(d: &Value, i: usize) {
    let c = &d["items"][i];
    popup(panel::name(raw(&c["kind"])), panel::detail(d, c));
    by("modal").set_scroll_top(0);
}
fn list(d: &Value) {
    popup(panel::name(raw(&d["tab"])), panel::list(d));
    by("modal").set_scroll_top(0);
}
fn editor(d: &Value, solo: bool) {
    let now = js_sys::Date::now() as i64 / 1000 + 9 * 3600 + if solo { 0 } else { 3600 };
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(now) else {
        return;
    };
    let at = format!("{}T{:02}:{:02}", t.date(), t.hour(), t.minute());
    popup(
        if solo {
            "단독 보고"
        } else {
            panel::name(raw(&d["tab"]))
        },
        panel::form(d, solo, &at),
    );
    by("modal").set_scroll_top(0);
}
pub(super) fn handle(key: &str) {
    if let Some(room) = key.strip_prefix("room-") {
        return fetch("decision", json!(room), Value::Null, Value::Null);
    }
    if let Some(tab) = key.strip_prefix("tab-") {
        return fetch(tab, Value::Null, Value::Null, Value::Null);
    }
    let mut d = ASSIGN.with_borrow(Clone::clone);
    let i = d["index"].as_u64().unwrap_or(0) as usize;
    if let Some(op) = key.strip_prefix("save-") {
        match body(&d, &d["items"][i], op) {
            Ok(b) => {
                label("hb-note", "저장 중…");
                send("council_action", Value::Null, b);
            }
            Err(s) => label("hb-note", s),
        }
        return;
    }
    if let Some(tab) = key.strip_prefix("switch-") {
        d["tab"] = json!(tab);
        d["room"] = Value::Null;
        d["source"] = Value::Null;
        list(&d);
    } else if let Some(i) = key
        .strip_prefix("open-")
        .and_then(|v| v.parse::<usize>().ok())
    {
        d["index"] = json!(i);
        show(&d, i);
    } else {
        match key {
            "new" | "solo" => editor(&d, key == "solo"),
            "refresh" => return open_item(d["items"][i]["id"].clone()),
            "reload" => return fetch(raw(&d["tab"]), d["room"].clone(), Value::Null, Value::Null),
            "back" => {
                d["source"] = Value::Null;
                list(&d);
            }
            _ => return,
        }
    }
    ASSIGN.set(d);
}
fn body(d: &Value, c: &Value, op: &str) -> Result<Value, &'static str> {
    let mut b = json!({"op":op});
    let create = matches!(
        op,
        "decision" | "joint" | "special" | "emergency" | "report" | "solo"
    );
    if create {
        b["title"] = json!(input("cc-title").value().trim());
        if !d["room"].is_null() {
            b["room"] = d["room"].clone();
        }
        if d["source"].is_object() {
            b["source"] = d["source"]["id"].clone();
            b["version"] = d["source"]["version"].clone();
        }
    } else {
        b["id"] = c["id"].clone();
        b["room"] = c["room"].clone();
    }
    for key in ["body", "text", "sent", "reply", "asked", "options"] {
        let id = format!("cc-{key}");
        if !has(&id) || (key == "text" && op == "request") {
            continue;
        }
        let value = by(&id)
            .unchecked_into::<web_sys::HtmlTextAreaElement>()
            .value();
        if value.trim().is_empty() {
            return Err("비어 있는 항목을 채워 주세요.");
        }
        b[key] = if key == "options" {
            json!(
                value
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
            )
        } else {
            json!(value.trim())
        };
    }
    if matches!(op, "agree" | "emergency") {
        if !input("cc-eligible").checked() {
            return Err("긴급 조치로 처리할 수 있는 사안인지 확인하세요.");
        }
        b["eligible"] = json!(true);
    }
    match op {
        "report" | "solo" => {
            let at = js_sys::Date::parse(&format!("{}+09:00", input("cc-at").value()));
            if !at.is_finite() || (at <= js_sys::Date::now()) != (op == "solo") {
                return Err("예정은 미래 시각, 단독 보고는 현재 또는 이전 시각을 선택하세요.");
            }
            b["op"] = json!("report");
            b["at"] = json!((at / 1000.) as i64);
            b["recipient"] = json!(input("cc-recipient").value().trim());
            b["solo"] = json!(op == "solo");
            if op == "report" {
                let i = select("cc-pair")
                    .value()
                    .parse::<usize>()
                    .map_err(|_| "보고할 부서와 보고자 두 명을 확인하세요.")?;
                let p = &d["pairs"][i];
                b["department"] = p["id"].clone();
                b["leader"] = p["leader"].clone();
                b["executive"] = p["executive"].clone();
            }
        }
        "emergency" => {
            b["category"] = json!("operations");
            b["amount"] = json!(
                input("cc-amount")
                    .value()
                    .parse::<u32>()
                    .ok()
                    .filter(
                        |v| u64::from(*v) <= d["settings"]["urgent_won"].as_u64().unwrap_or(100000)
                    )
                    .ok_or("표시된 한도 안에서 비용을 원 단위로 입력하세요.")?
            );
        }
        "yes" | "no" => {
            b["op"] = json!("ballot");
            b["yes"] = json!(op == "yes");
        }
        _ => {}
    }
    Ok(b)
}

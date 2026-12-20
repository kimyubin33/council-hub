use super::*;

fn data() -> Value {
    VIEW.with_borrow(|v| {
        v.as_ref()
            .and_then(|v| v.account.live())
            .map(|a| a.hub["workload"].clone())
            .unwrap_or_default()
    })
}
pub(super) fn detail() {
    let w = data();
    popup("최근 4주 분담", ui::work::detail(&w));
}
pub(super) fn exams() {
    let w = data();
    popup("시험 기간 설정", ui::work::exam_editor(&w));
    ASSIGN.set(w);
}
pub(super) fn submit_exams() {
    let mut days = (0..4)
        .map(|i| input(&format!("hb-exam-{i}")).value())
        .filter(|d| !d.is_empty())
        .collect::<Vec<_>>();
    days.sort();
    if days
        .windows(2)
        .any(|a| js_sys::Date::parse(&a[1]) - js_sys::Date::parse(&a[0]) < 14. * 86400000.)
    {
        label(
            "hb-note",
            "시험 기간은 서로 겹칠 수 없습니다. 시작일을 14일 이상 띄워 주세요.",
        );
        return;
    }
    let revision = ASSIGN.with_borrow(|v| v["revision"].clone());
    send(
        "exams",
        Value::Null,
        json!({"revision":revision,"periods":days}),
    );
}

pub(super) fn action(key: &str, confirm: bool) {
    let Some((op, id)) = key.split_once('-') else {
        return;
    };
    let Some(t) = ASSIGN.with_borrow(|v| rows(&v["tasks"]).iter().find(|t| t["id"] == id).cloned())
    else {
        return;
    };
    let today = crate::calendar::date(js_sys::Date::now() as i64 / 1000).to_string();
    if !confirm {
        let html = ASSIGN.with_borrow(|v| ui::work::form(&t, v, op, &today));
        if !html.is_empty() {
            popup("할 일 조정", html);
            if op == "request" {
                focus("hb-reason");
            }
        }
        return;
    }
    let mut body = json!({"op":op,"revision":t["revision"]});
    match op {
        "request" => {
            let reason = input("hb-reason").value();
            if reason.trim().is_empty() {
                label("hb-note", "사유를 한 줄로 적어 주세요.");
                return;
            }
            body["reason"] = json!(reason.trim());
        }
        "weight" => {
            body["weight"] = json!(select("hb-weight").value().parse::<i32>().ok());
            if body["weight"] == t["weight"] {
                label("hb-note", "달라진 무게를 선택하세요.");
                return;
            }
        }
        "reassign" => {
            let owner = select("hb-owner").value();
            let backup = select("hb-backup").value();
            let due = input("hb-due").value();
            if owner.is_empty()
                || backup.is_empty()
                || owner == backup
                || t["owner_id"] == owner
                || due < today
            {
                label(
                    "hb-note",
                    "기존 담당자와 다른 새 담당자, 별도의 부담당자와 오늘 이후 기한을 선택하세요.",
                );
                return;
            }
            if has("hb-record") {
                let mid = select("hb-record").value();
                if mid.is_empty() {
                    label("hb-note", "확정된 재배정 회의록을 선택하세요.");
                    return;
                }
                body["minutes_id"] = json!(mid);
            }
            body["owner_id"] = json!(owner);
            body["backup_id"] = json!(backup);
            body["due"] = json!(due);
        }
        "accept" | "decline" | "cancel" => {}
        _ => return,
    }
    save(t["id"].clone(), body);
}

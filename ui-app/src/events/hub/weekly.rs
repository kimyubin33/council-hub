use super::*;
pub(super) fn open() {
    if let Some(data) =
        VIEW.with_borrow(|v| Some(v.as_ref()?.account.live()?.hub["weekly"].clone()))
    {
        next();
        popup("정기 회의·주간 점검", ui::weekly::dialog(&data));
        ASSIGN.set(data);
    }
}
pub(super) fn save(schedule: bool) {
    let data = ASSIGN.with_borrow(Clone::clone);
    let revision = |v: &Value| v["revision"].as_i64().unwrap_or_default();
    let body = if schedule {
        let first = input("hb-first-day").value();
        let at = input("hb-at").value();
        let Some((h, m)) = at
            .split_once(':')
            .and_then(|(h, m)| Some((h.parse::<i32>().ok()?, m.parse::<i32>().ok()?)))
        else {
            label("hb-note", "시작 시간을 확인하세요.");
            return;
        };
        let cfg = &data["config"];
        if first.as_str() < raw(&data["today"])
            || (cfg.is_object() && first.as_str() <= raw(&data["weeks"][0]["sunday"]))
        {
            label(
                "hb-note",
                "첫 설정은 오늘부터, 일정 변경은 다음 월요일부터 가능합니다.",
            );
            return;
        }
        json!({"op":"schedule","first_day":first,"at_minute":h*60+m,"every_weeks":if select("hb-every").value()=="4"{4}else{2},"revision":revision(cfg)})
    } else {
        let w = &data["weeks"][0];
        let mut body =
            json!({"op":"check","monday":w["monday"],"revision":revision(ui::weekly::my_note(w))});
        for key in ["finished", "planned", "blocked"] {
            let value = input(&format!("hb-{key}")).value();
            if value.trim().is_empty() {
                label(
                    "hb-note",
                    "세 줄을 모두 입력하세요. 막힌 일이 없다면 ‘없음’으로 적어 주세요.",
                );
                focus(&format!("hb-{key}"));
                return;
            }
            body[key] = json!(value.trim());
        }
        body
    };
    label("hb-note", "저장 중…");
    send("weekly", Value::Null, body);
}

use super::*;
use crate::view::plain;
thread_local! {
    static PROFILE: RefCell<Value>=const{RefCell::new(Value::Null)};
    static AUDIT: RefCell<Value>=const{RefCell::new(Value::Null)};
}
pub(super) fn clear() {
    admissions::clear();
    PROFILE.set(Value::Null);
    AUDIT.set(Value::Null);
}
fn checked(v: bool) -> &'static str {
    if v { "checked" } else { "" }
}
fn clock(v: &Value, default: i64) -> String {
    let m = v.as_i64().unwrap_or(default);
    format!("{:02}:{:02}", m / 60, m % 60)
}
fn flags(p: &Value) -> String {
    let mut html = String::from(r#"<div class="hb-flags"><b>종류</b><b>앱</b><b>모바일</b>"#);
    for (key, name) in ui::KINDS {
        let locked = ui::mandatory(key);
        html += &format!("<span>{name}{}</span>", if locked { " · 필수" } else { "" });
        for channel in ["app", "mobile"] {
            let on = locked || !rows(&p[channel]).iter().any(|v| v == key);
            html += &format!(
                r#"<input type="checkbox" aria-label="{name} {channel}" id="hb-{channel}-{key}" {} {}>"#,
                checked(on),
                if locked { "disabled" } else { "" }
            );
        }
    }
    html += "</div>";
    // Preserve the desktop preference when saving other notification settings.
    let ai = if cfg!(feature = "mobile") {
        format!(
            r#"<input hidden type="checkbox" id="hb-ai" {}>"#,
            checked(p["local_ai"] == true)
        )
    } else {
        format!(
            r#"<div class="la-desktop"><div class="hb-times"><label><input type="checkbox" id="hb-ai" {}> 자체 AI 사용</label><button id="la-expand">이 PC의 모델 설정</button></div>
    <small>사용 여부는 설정 저장을 누르면 계정에 적용됩니다. 모델 선택은 이 PC에만 저장됩니다.</small><div id="la-host"></div></div>"#,
            checked(p["local_ai"] == true)
        )
    };
    html + &format!(
        r#"<small>방해 금지 중에는 알림을 모아 두고, 종료 후 결재 요청과 대행을 먼저 표시합니다.</small>
    <div class="hb-times"><label><input type="checkbox" id="hb-quiet" {}> 방해 금지</label><input type="time" aria-label="시작" id="hb-begin" value="{}"> – <input type="time" aria-label="종료" id="hb-end" value="{}"> 한국 시간</div>
    <div class="hb-times"><label><input type="checkbox" id="hb-mascot" {}> 알림 캐릭터</label><label><input type="checkbox" id="hb-reduced" {}> 동작 줄이기</label><button id="nt-preview">알림 미리보기</button></div>
    <small id="nt-note" role="status"></small>{ai}"#,
        checked(p["quiet"].is_array()),
        clock(&p["quiet"][0], 1320),
        clock(&p["quiet"][1], 480),
        checked(p["mascot"] == true),
        checked(p["reduced"] == true)
    )
}
fn render(v: &Value) {
    let mut body = format!(
        r#"<div class="hb-dialog"><div class="row"><div><h2>{}</h2><small>{}</small></div><button id="hb-security">{} · 2단계 인증 {}</button></div>
    <h3>로그인 기기</h3>"#,
        esc(&v["name"]),
        esc(&v["email"]),
        if v["google_only"] == true {
            "Google"
        } else {
            "비밀번호"
        },
        if v["totp"] == true {
            "사용 중"
        } else {
            "설정"
        }
    );
    for d in rows(&v["sessions"]) {
        let action = if d["current"] == true {
            "이 기기".to_owned()
        } else {
            format!(
                r#"<button id="hb-revoke-{}">원격 로그아웃</button>"#,
                esc(&d["session_id"])
            )
        };
        body += &format!(
            r#"<div class="hb-line"><span>{} · {} UTC</span>{action}</div>"#,
            esc(&d["device_name"]),
            plain(
                &raw(&d["last_used_at"])
                    .replace('T', " ")
                    .chars()
                    .take(16)
                    .collect::<String>()
            )
        );
    }
    if v["join_review"] == true && !cfg!(feature = "mobile") {
        body += r#"<button id="hb-join-list">가입 신청</button> "#;
    }
    if v["admin"].is_object() {
        body += r#"<button id="hb-admin">구성원 · 부서 · 임기 · 계정 과목 · 서버</button>"#;
    }
    if v["departments"].is_array() {
        body += r#" <button id="hb-invites">구성원 초대 · 승인</button>"#;
    }
    body += "<h3>알림 및 기능</h3>";
    #[cfg(feature = "mobile")]
    {
        body += r#"<button id="hb-push">이 기기에 푸시 알림 연결</button><p id="hb-push-status" role="status">휴대전화에는 새 알림이 있다는 안내만 표시합니다. 내용은 앱에서 확인하세요.</p>"#;
    }
    body += &flags(&v["prefs"]);
    body += r#"<p id="hb-note" role="status"></p><button class="primary" id="hb-save">설정 저장</button></div>"#;
    popup("내 설정", body);
}
fn admin() {
    PROFILE.with_borrow(|v|{
        let a=&v["admin"];
        if !a.is_object(){return;}
        let mut s=String::from(r#"<div class="hb-dialog"><button id="settings-account">운영 설정 및 변경 요청</button><h3>구성원과 역할</h3>"#);
        for m in rows(&a["members"]){
            let role=serde_json::from_value::<core_types::Role>(m["role"].clone()).map_or("—",|r|r.label());
            s+=&format!(r#"<div class="hb-line"><span>{}</span><small>{} {role}</small></div>"#,esc(&m["name"]),esc(&m["department"]));
        }
        s+="<h3>임기</h3>";
        for t in rows(&a["terms"]){s+=&format!("<p>{} · {} ~ {}</p>",esc(&t["name"]),esc(&t["from"]),esc(&t["to"]));}
        for (k,title) in [("departments","부서"),("accounts","계정 과목")]{s+=&format!("<h3>{title}</h3><p>{}</p>",rows(&a[k]).iter().map(esc).collect::<Vec<_>>().join(", "));}
        s+=&format!("<h3>연결 서버</h3><p>{}</p><h3>AI 사용 한도</h3><p>운영 설정에서 클라우드 AI 사용 여부와 한도를 확인할 수 있습니다. 자체 AI는 한도에 포함되지 않습니다.</p></div>",esc(&a["server"]));
        popup("관리 현황",s);
    })
}
fn profile() {
    let Some(t) = term() else {
        return;
    };
    let seq = next();
    popup(
        "내 설정",
        r#"<p id="hb-note">설정을 불러오고 있습니다…</p>"#.into(),
    );
    spawn_local(async move {
        let v = async {
            let mut v = call(t, json!({"action":"profile"})).await?;
            v["sessions"] = call(t, json!({"action":"devices"})).await?["sessions"].take();
            Ok::<_, String>(v)
        }
        .await;
        if seq != DIALOG.get() || !dialog().open() {
            return;
        }
        match v {
            Ok(v) => {
                render(&v);
                PROFILE.set(v);
            }
            Err(e) => error(&e),
        }
    })
}
fn invites() {
    let Some(t) = term() else {
        return;
    };
    let seq = next();
    popup(
        "구성원 초대 · 승인",
        r#"<p id="hb-note">초대 목록을 확인하고 있습니다…</p>"#.into(),
    );
    spawn_local(async move {
        let result = call(t, json!({"action":"invites"})).await;
        if seq != DIALOG.get() || !dialog().open() {
            return;
        }
        let data = match result {
            Ok(v) => v,
            Err(e) => {
                error(&e);
                return;
            }
        };
        let role =
            VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.role));
        let mut s = String::from(
            r#"<div class="hb-dialog"><p>초대 링크는 학회장과 부학회장이 모두 승인한 뒤 사용할 수 있습니다.</p>"#,
        );
        PROFILE.with_borrow(|profile|{
            let departments=rows(&profile["departments"]);
            if profile["admin"].is_object(){
                s+=r#"<label>이메일<input type="email" id="hb-email"></label><div class="hb-pair"><label>역할<select id="hb-role">"#;
                for r in [core_types::Role::DeptLead,core_types::Role::Treasurer,core_types::Role::Auditor,core_types::Role::Admin,core_types::Role::President,core_types::Role::VicePresident]{
                    s+=&format!(r#"<option value="{}">{}</option>"#,esc(&json!(r)),r.label());
                }
                s+=r#"</select></label><label>부서 · 부장과 총무만 선택<select id="hb-department"><option value="">소속 없음</option>"#;
                for d in departments{s+=&format!(r#"<option value="{}">{}</option>"#,esc(&d["id"]),esc(&d["name"]));}
                s+=r#"</select></label></div><button id="hb-invite" class="primary">초대 변경 요청</button>"#;
            }
            s+="<h3>가입 전 초대</h3>";
            for i in rows(&data["invites"]).iter().filter(|i|i["term_id"]==json!(t)){
                let label=serde_json::from_value::<core_types::Role>(i["role"].clone()).map_or("—",|r|r.label());
                let dep=departments.iter().find(|d|d["id"]==i["department_id"]).map(|d|esc(&d["name"])).unwrap_or_default();
                let p=i["president_approved"]==true;
                let v=i["vice_president_approved"]==true;
                let state=|ok:bool|if ok{"승인"}else{"대기"};
                s+=&format!(r#"<article><p>{} · {dep} {label}</p><small>학회장 {} · 부학회장 {} </small>"#,esc(&i["email"]),state(p),state(v));
                if role==Some(core_types::Role::President)&&!p||role==Some(core_types::Role::VicePresident)&&!v{
                    s+=&format!(r#"<button id="hb-approve-{}">초대 승인</button>"#,esc(&i["invite_id"]));
                }
                s+="</article>";
            }
        });
        s += r#"<p id="hb-note"></p><button id="hb-personal">내 설정</button></div>"#;
        popup("구성원 초대 · 승인", s);
    })
}
fn minute(id: &str) -> Option<i32> {
    let v = input(id).value();
    let (h, m) = v.split_once(':')?;
    Some(h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?)
}
fn save() {
    let muted = |ch: &str| {
        ui::KINDS
            .iter()
            .filter_map(|(k, _)| {
                (!ui::mandatory(k) && !input(&format!("hb-{ch}-{k}")).checked()).then_some(*k)
            })
            .collect::<Vec<_>>()
    };
    let quiet = if input("hb-quiet").checked() {
        let (Some(a), Some(b)) = (minute("hb-begin"), minute("hb-end")) else {
            label("hb-note", "시작과 종료 시간을 입력하세요.");
            return;
        };
        if a == b {
            label("hb-note", "시작과 종료 시간을 다르게 지정하세요.");
            return;
        }
        Some([a, b])
    } else {
        None
    };
    send(
        json!({"action":"preferences","body":{"app":muted("app"),"mobile":muted("mobile"),"quiet":quiet,"mascot":input("hb-mascot").checked(),"reduced":input("hb-reduced").checked(),"local_ai":input("hb-ai").checked()}}),
    );
}
fn security() {
    if PROFILE.with_borrow(|v| v["google_only"] == true) {
        let info = if PROFILE.with_borrow(|v| v["totp"] == true) {
            "Google 로그인 후 인증 앱 번호를 입력합니다. 인증 앱을 분실했다면 담당자에게 본인 확인을 요청하세요."
        } else {
            "가입을 승인받은 Google 계정으로 로그인합니다. 계정 변경이 필요하면 등록 담당자에게 문의하세요."
        };
        popup(
            "계정 보안",
            format!(
                r#"<div class="hb-dialog"><h3>Google 계정 로그인</h3><p>{info}</p><button id="hb-personal">돌아가기</button></div>"#
            ),
        );
        return;
    }
    let role = VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.profile.member.role));
    let google = if GOOGLE.get()
        && matches!(
            role,
            Some(core_types::Role::DeptLead | core_types::Role::Treasurer)
        ) {
        r#"<h3>Google 로그인</h3><p>로그인 후 5분 안에 같은 이메일의 Google 계정을 연결하세요. 다음부터 로그인 화면에서 Google을 선택할 수 있습니다.</p>
        <button id="hb-google-link">Google 계정 연결</button><button hidden id="hb-google-cancel">연결 취소</button>
        <p id="hb-google-note" role="status"></p><h3>비밀번호와 인증 앱</h3>"#
    } else {
        ""
    };
    let extra = if PROFILE.with_borrow(|v| v["totp"] == true) {
        r#"<label>인증 앱의 새 코드<input id="hb-code" inputmode="numeric" maxlength="6"></label>"#
    } else {
        r#"<p>현재 비밀번호를 입력하고 2단계 인증을 등록할 수 있습니다.</p><button id="hb-enroll">인증 앱 등록</button>"#
    };
    popup(
        "계정 보안",
        format!(
            r#"<div class="hb-dialog">{google}<p>비밀번호 변경 또는 2단계 인증 등록을 마치면 다른 기기에서 로그아웃됩니다.</p>
        <label>현재 비밀번호<input type="password" autocomplete="current-password" id="hb-current"></label>{extra}
        <label>새 비밀번호 · 10자 이상<input type="password" autocomplete="new-password" id="hb-next"></label>
        <label>새 비밀번호 확인<input type="password" autocomplete="new-password" id="hb-repeat"></label>
        <p id="hb-note" role="alert"></p><button id="hb-personal">돌아가기</button> <button class="primary" id="hb-password">비밀번호 변경</button></div>"#
        ),
    );
}
fn link_google() {
    if !GOOGLE.get() || !has("hb-google-link") || by("hb-google-link").hidden() {
        return;
    }
    let seq = next();
    visible("hb-google-link", false);
    visible("hb-google-cancel", true);
    label(
        "hb-google-note",
        "기본 브라우저에서 Google 계정을 선택하세요.",
    );
    spawn_local(async move {
        let reply = api::call("google_link", json!({})).await;
        if seq != DIALOG.get() || !dialog().open() || !has("hb-google-note") {
            return;
        }
        visible("hb-google-cancel", false);
        visible("hb-google-link", reply != Ok(Value::Bool(true)));
        label(
            "hb-google-note",
            match &reply {
                Ok(Value::Bool(true)) => "Google 계정을 연결했습니다.",
                Err(s) => s,
                _ => "계정 연결 결과를 확인할 수 없습니다.",
            },
        );
    });
}
fn send(r: Value) {
    let Some(t) = term() else {
        return;
    };
    let seq = next();
    label("hb-note", "처리 중입니다…");
    spawn_local(async move {
        let action = r["action"].clone();
        let res = call(t, r).await;
        if seq != DIALOG.get() || !dialog().open() || !has("hb-note") {
            return;
        }
        match res {
            Ok(v) if v["invite_link"].is_string() => popup(
                "초대 요청 등록",
                format!(
                    r#"<div class="hb-dialog"><p>아래 링크는 한 번만 표시됩니다. 본인에게만 안전하게 전달하세요. 두 사람의 승인 후 가입할 수 있습니다.</p><code>{}</code><button id="hb-invites">초대 목록</button></div>"#,
                    esc(&v["invite_link"])
                ),
            ),
            Ok(_) if action == "authorize" => invites(),
            Ok(v) if action == "preferences" => {
                VIEW.with_borrow_mut(|s| {
                    if let Some(vw) = s
                        && let Account::Server(a) = &mut vw.account
                        && a.hub.is_object()
                    {
                        a.hub["prefs"] = v;
                    }
                });
                load();
                alerts::overlay::sync();
                label("hb-note", "설정을 저장했습니다.");
                super::super::assistant::refresh();
            }
            Ok(v) if v["uri"].is_string() => {
                let secret = raw(&v["uri"])
                    .split(['?', '&'])
                    .find_map(|p| p.strip_prefix("secret="))
                    .unwrap_or_default();
                popup(
                    "2단계 인증 등록",
                    format!(
                        r#"<div class="hb-dialog"><p>인증 앱에 아래 설정 키를 직접 입력한 뒤 5분 안에 확인하세요. 이 키를 다른 사람과 공유하지 마세요.</p><code>{}</code><label>6자리 인증 코드<input id="hb-code" inputmode="numeric" maxlength="6"></label><p id="hb-note"></p><button class="primary" id="hb-confirm">등록 확인</button></div>"#,
                        plain(secret)
                    ),
                );
            }
            Ok(_) => profile(),
            Err(e) => error(&e),
        }
    })
}

fn audit() {
    popup("감사 로그",r#"<div class="hb-dialog hb-audit"><div class="hb-times"><input id="hb-filter" aria-label="사람, 동작, 대상" placeholder="사람, 동작, 대상" maxlength="120"><input id="hb-from" type="date" aria-label="시작 날짜"> – <input id="hb-to" type="date" aria-label="종료 날짜"><button id="hb-filter-go">조회</button><button id="hb-csv">CSV 내보내기</button></div><p id="hb-note"></p><div id="hb-entries"></div></div>"#.into());
    list(false, false);
}
fn field(id: &str) -> Option<String> {
    let s = input(id).value().trim().to_owned();
    (!s.is_empty()).then_some(s)
}
fn list(more: bool, export: bool) {
    let Some(t) = term() else {
        return;
    };
    let mut req = json!({"action":"audit","q":field("hb-filter"),"from":field("hb-from"),"to":field("hb-to")});
    if more
        && let Some(previous) =
            AUDIT.with_borrow(|v| (v["filter"] == req).then(|| v["next"].clone()))
    {
        req["before_seq"] = previous;
    }
    let append = req["before_seq"].is_number();
    let seq = next();
    label("hb-note", "기록을 확인하고 있습니다…");
    spawn_local(async move {
        let mut csv = String::from("\u{feff}시간(KST),사람,동작,대상,대상 ID,이전,이후\r\n");
        loop {
            let result = call(t, req.clone()).await;
            if seq != DIALOG.get() || !dialog().open() || !has("hb-entries") {
                return;
            }
            let data = match result {
                Ok(v) => v,
                Err(e) => {
                    error(&e);
                    return;
                }
            };
            let entries = rows(&data["entries"]);
            let mut html = String::new();
            for e in entries {
                let fields = ui::audit_fields(e);
                if export {
                    csv += &ui::csv_row(&fields);
                    continue;
                }
                let [at, user, action, kind, id, from, to] = fields.map(|s| plain(&s));
                html += &format!(
                    r#"<article><small>{at} · {user}</small><b>{action} · {kind}</b><code>{id}</code><p>{from} → {to}</p></article>"#
                );
            }
            if export {
                if data["next"].is_number() {
                    req["before_seq"] = data["next"].clone();
                    continue;
                }
                let result =
                    ledger::save_file(csv.as_bytes(), "text/csv;charset=utf-8", "audit.csv");
                label(
                    "hb-note",
                    if result.is_ok() {
                        "조회 조건에 맞는 CSV를 만들었습니다."
                    } else {
                        "CSV 저장에 실패했습니다."
                    },
                );
            } else {
                if append {
                    if has("hb-more") {
                        by("hb-more").remove();
                    }
                    html = by("hb-entries").inner_html() + &html;
                }
                if data["next"].is_number() {
                    html += r#"<button id="hb-more">이전 기록 더 보기</button>"#;
                }
                by("hb-entries").set_inner_html(&html);
                let _ = req.as_object_mut().map(|v| v.remove("before_seq"));
                AUDIT.set(json!({"filter":req,"next":data["next"]}));
                label(
                    "hb-note",
                    if entries.is_empty() {
                        "해당 기록이 없습니다."
                    } else {
                        "한국 시간 기준 · 변경 전 → 변경 후 · 비공개 값은 제외합니다."
                    },
                );
            }
            return;
        }
    })
}
pub(super) fn handle(k: &str) {
    match k {
        #[cfg(feature = "mobile")]
        "push" => alerts::sync_push(true),
        "profile" | "personal" => profile(),
        "admin" => admin(),
        "save" => save(),
        "security" => security(),
        "google-link" => link_google(),
        "google-cancel" => cancel_google(),
        "enroll" => send(
            json!({"action":"security","body":{"operation":"enroll","password":input("hb-current").value()}}),
        ),
        "confirm" => send(
            json!({"action":"security","body":{"operation":"confirm","code":input("hb-code").value()}}),
        ),
        "password" => {
            let new = input("hb-next").value();
            if new.chars().count() < 10 || new != input("hb-repeat").value() {
                label(
                    "hb-note",
                    "새 비밀번호를 10자 이상으로 두 번 똑같이 입력하세요.",
                );
                return;
            }
            send(
                json!({"action":"security","body":{"operation":"password","password":input("hb-current").value(),"new_password":new,"code":has("hb-code").then(||input("hb-code").value())}}),
            );
        }
        "audit" | "log" => audit(),
        "invites" => invites(),
        "invite" => {
            let dep = select("hb-department").value();
            send(
                json!({"action":"invite","email":input("hb-email").value(),"role":select("hb-role").value(),"department_id":(!dep.is_empty()).then_some(dep)}),
            );
        }
        _ if k.starts_with("approve-") => send(json!({"action":"authorize","id":&k[8..]})),
        "filter-go" => list(false, false),
        "more" => list(true, false),
        "csv" => list(false, true),
        _ if k.starts_with("revoke-") => send(json!({"action":"revoke","id":&k[7..]})),
        _ => {}
    }
}

mod alerts;
mod assistant;
mod bank;
mod budgets;
mod calendar;
mod chat;
mod closing;
mod connection;
mod expenses;
mod files;
mod hub;
mod ledger;
#[cfg(not(feature = "mobile"))]
mod local_ai;
mod opening;
mod precheck;
mod receipts;
mod reviews;
mod rules;
mod settings;
mod team;
mod updates;
use crate::{
    api,
    dom::*,
    live::Live,
    view::{Account, View, icon},
};
use core_types::{
    TermId,
    workspace::{Read, Response, Workspace},
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, KeyboardEvent, MouseEvent};

thread_local! {
    static REQUEST: Cell<u64> = const {Cell::new(0)};
    static VIEW: RefCell<Option<View>> = const {RefCell::new(None)};
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static CONFIGURED:Cell<bool> = const {Cell::new(false)};
    static GOOGLE: Cell<bool> = const { Cell::new(false) };
    static ENROLLMENT: Cell<u64> = const { Cell::new(0) };
}

fn render(view: &View, reset: bool) {
    let desk = view.page == 1 && !view.account.demo();
    class("space", "review-space", desk);
    class(
        "space",
        "cl-space",
        view.page == 3 && (cfg!(feature = "mobile") || !view.account.demo()),
    );
    class(
        "space",
        "chat-space",
        view.page == 2 && !view.room_picker() && view.tab == 0 && !view.account.demo(),
    );
    if reset {
        rules::lookup::reset();
        chat::clear();
        by("nav").set_inner_html(&view.nav());
        #[cfg(not(feature = "mobile"))]
        label("page-title", crate::view::MENU[view.page].1);
        #[cfg(feature = "mobile")]
        {
            by("page-title").set_inner_html(&view.phone_title());
            attr("space", "data-page", &view.page.to_string());
            class("space", "m-rooms", view.room_picker());
            visible("content", !view.room_picker());
        }
        label(
            "mode",
            if view.account.demo() {
                "체험 모드"
            } else if view
                .account
                .live()
                .is_some_and(|a| a.space.profile.read_only)
            {
                "읽기 전용"
            } else {
                view.account.role_label()
            },
        );
        let avatar = if view.account.demo() {
            "지"
        } else {
            view.account.role_label()
        };
        label("account", &avatar.chars().take(1).collect::<String>());
        visible("bell", view.account.allows(1));
        visible("go-records", view.account.allows(7));
        let side = if cfg!(feature = "mobile")
            && (view.page == 3 || view.page == 2 && !view.room_picker())
        {
            String::new()
        } else {
            view.side()
        };
        visible("list", !side.is_empty());
        by("list").set_inner_html(&side);
        if view.room_picker() {
            by("list").set_scroll_top(0);
        }
        alerts::badges();
        by("content").set_inner_html(&view.main());
        if cfg!(feature = "mobile")
            && view.page == 3
            && view
                .account
                .live()
                .is_some_and(|a| a.space.profile.read_only)
            && document().get_element_by_id("cl-new").is_some()
        {
            visible("cl-new", false);
        }
        by("content").set_scroll_top(0);
    }
    visible("inspector", view.panel);
    attr(
        "toggle-panel",
        "aria-expanded",
        if view.panel { "true" } else { "false" },
    );
    if view.panel {
        by("inspector").set_inner_html(&view.panel_html());
        if cfg!(feature = "mobile") {
            by("inspector").set_scroll_top(0);
            if view.account.demo()
                && view.page == 3
                && document().get_element_by_id("cl-title").is_some()
            {
                for id in ["cl-repeat", "cl-alarm"] {
                    attr(id, "disabled", "");
                }
                label("cl-save", "체험용으로 추가");
            }
        }
    } else {
        label("inspector", "");
    }
    if desk && let Some(live) = view.account.live() {
        reviews::editor_status(&live.reviews);
    }
    if desk && document().get_element_by_id("review-panel").is_some() {
        visible("review-panel", !view.panel);
    }
    let checked = view.account.live().and_then(|live| {
        let d = &live.reviews;
        if !desk || connection::offline() || d.busy || d.retry.is_some() {
            return None;
        }
        Some((
            live.space.profile.member.term_id,
            d.editor.as_ref()?.subject()?,
        ))
    });
    precheck::sync(false, checked);
    assistant::sync(view);
}

fn change(reset: bool, f: impl FnOnce(&mut View)) {
    VIEW.with_borrow_mut(|current| {
        if let Some(v) = current {
            f(v);
            render(v, reset)
        }
    });
}
fn session(account: Option<Account>) {
    precheck::sync(false, None);
    assistant::reset();
    connection::reset();
    hub::reset();
    calendar::reset();
    chat::clear();
    invalidate();
    settings::reset();
    expenses::reset();
    receipts::reset();
    dialog().close();
    notice("warning", "");
    let active = account.is_some();
    for id in ["bar-menu", "rail", "space"] {
        visible(id, active);
    }
    visible("entrance", !active);
    class("shell", "signed-out", !active);
    for id in ["email", "password", "code"] {
        input(id).set_value("");
    }
    second_factor(false);
    VIEW.set(account.map(|a| View::new(a, wide())));
    alerts::reset();
    if active {
        change(true, |_| {});
        hub::load();
        focus("content");
    } else {
        for id in [
            "nav",
            "list",
            "content",
            "inspector",
            "dialog-body",
            "mode",
            "page-title",
            "account",
        ] {
            label(id, "");
        }
        focus("email");
    }
}

fn password(show: bool) {
    input("password").set_type(if show { "text" } else { "password" });
    let title = if show {
        "비밀번호 숨기기"
    } else {
        "비밀번호 표시"
    };
    attr("show-password", "aria-label", title);
    attr("show-password", "title", title);
    by("show-password").set_inner_html(&icon(if show { "hide" } else { "eye" }));
}

fn second_factor(enabled: bool) {
    team::clear();
    ENROLLMENT.set(ENROLLMENT.get().wrapping_add(1));
    class("login", "enrolling", false);
    for id in [
        "officer",
        "officer-claim",
        "officer-setup",
        "office-existing",
    ] {
        visible(id, false);
    }
    label("office-key", "");
    label("officer-term", "");
    label("office-time", "");
    input("office-code").set_value("");
    input("office-password").set_value("");
    input("office-consent").set_checked(false);
    visible("second-factor", enabled);
    visible("back", enabled);
    visible("demo", !enabled);
    visible("credentials", !enabled);
    visible("google-login", GOOGLE.get() && !enabled);
    label(
        "login-title",
        if enabled {
            "2단계 인증"
        } else {
            "학생회 업무실"
        },
    );
    label(
        "login-desc",
        if enabled {
            "인증 앱의 6자리 번호를 입력하세요."
        } else if !CONFIGURED.get() {
            "서버 연결 전에도 체험 모드를 이용할 수 있어요."
        } else {
            "초대받은 계정으로 로그인하세요."
        },
    );
    label("submit", if enabled { "인증하기" } else { "로그인" });
    input("code").set_value("");
    input("password").set_value("");
    password(false);
    notice("login-error", "");
    if enabled {
        focus("code");
    }
}
fn officer_screen(data: &Value) {
    let claim = data["code_required"] == true;
    second_factor(!claim);
    class("login", "enrolling", true);
    for id in ["demo", "credentials", "google-login"] {
        visible(id, false);
    }
    visible("back", true);
    visible("officer", true);
    visible("officer-claim", claim);
    visible(
        "office-existing",
        claim && data["password_required"] == true,
    );
    let role = match data["role"].as_str() {
        Some("PRESIDENT") => "학회장",
        Some("VICE_PRESIDENT") => "부학회장",
        _ => {
            second_factor(false);
            notice("login-error", "직책 정보를 확인할 수 없습니다.");
            return;
        }
    };
    label(
        "officer-term",
        &format!("{} · {role}", data["term"].as_str().unwrap_or_default()),
    );
    if claim {
        label("login-title", "임원 첫 등록");
        label(
            "login-desc",
            "임기와 직책을 확인한 뒤 본인에게 전달된 코드를 입력하세요.",
        );
        label("submit", "코드 확인");
        focus("office-code");
    } else {
        if let Some(key) = data["setup_key"].as_str() {
            visible("officer-setup", true);
            label("office-key", key);
            label("login-title", "인증 앱 등록");
            label(
                "login-desc",
                "새 키를 등록하고 6자리 인증번호를 입력하세요.",
            );
        } else {
            label(
                "login-desc",
                "기존 인증 앱에 표시된 6자리 번호를 입력하세요.",
            );
        }
        label("submit", "직책 활성화 및 로그인");
        focus("code");
    }
    let epoch = ENROLLMENT.get();
    let seconds = data["expires_in"].as_u64().unwrap_or(600).min(600);
    let until = js_sys::Date::now() + seconds as f64 * 1000.0;
    spawn_local(async move {
        while ENROLLMENT.get() == epoch {
            let remaining = ((until - js_sys::Date::now()) / 1000.0).ceil().max(0.0) as u64;
            label(
                "office-time",
                &format!(
                    "남은 입력 시간  {}분 {:02}초",
                    remaining / 60,
                    remaining % 60
                ),
            );
            if remaining == 0 {
                label("office-key", "");
                if !BUSY.get() {
                    break;
                }
            }
            let _ =
                wasm_bindgen_futures::JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
                    let _ = window()
                        .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 1000);
                }))
                .await;
        }
        if ENROLLMENT.get() == epoch {
            cancel_google();
            second_factor(false);
            notice(
                "login-error",
                if claim {
                    "입력 시간이 지났습니다. 같은 Google 계정으로 다시 로그인하세요."
                } else {
                    "등록 시간이 지났습니다. 임원 코드를 재발급받으세요."
                },
            );
        }
    });
}
fn busy(value: bool) {
    BUSY.set(value);
    for id in [
        "submit",
        "back",
        "demo",
        "password",
        "email",
        "code",
        "show-password",
        "google-login",
        "office-code",
        "office-password",
        "office-consent",
    ] {
        let _ = by(id).toggle_attribute_with_force("disabled", value);
    }
    class("login", "waiting", value);
}

fn submit(e: Event) {
    e.prevent_default();
    if BUSY.get() {
        return;
    }
    if team::active() {
        return team::submit();
    }
    let error = |field: &str, s: &str| {
        notice("login-error", s);
        focus(field);
    };
    if !CONFIGURED.get() {
        input("password").set_value("");
        error(
            "demo",
            "시험 서버가 설정되지 않았습니다. 체험 모드로 둘러볼 수 있습니다.",
        );
        return;
    }
    let args = if !by("officer-claim").hidden() {
        let code = input("office-code")
            .value()
            .trim()
            .replace(['-', ' '], "")
            .to_ascii_uppercase();
        if code.len() != 16
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b))
        {
            return error("office-code", "전달받은 코드 16자리를 확인하세요.");
        }
        let password = (!by("office-existing").hidden()).then(|| input("office-password").value());
        if password.as_ref().is_some_and(|s| s.is_empty()) {
            return error(
                "office-password",
                "기존 학생회 업무실 비밀번호를 입력하세요.",
            );
        }
        if !input("office-consent").checked() {
            return error(
                "office-consent",
                "등록에 필요한 정보 사용 동의를 확인하세요.",
            );
        }
        input("office-code").set_value("");
        input("office-password").set_value("");
        json!({"step":"officer","code":code,"password":password,"consent":true})
    } else if by("second-factor").hidden() {
        let email = input("email");
        if email.value().trim().is_empty() || !email.check_validity() {
            return error("email", "올바른 이메일 주소를 입력하세요.");
        }
        let password = input("password").value();
        if password.is_empty() {
            return error("password", "비밀번호를 입력하세요.");
        }
        input("password").set_value("");
        json!({"step":"password","email":email.value().trim(),"password":password})
    } else {
        let code = input("code").value();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return error("code", "인증번호는 숫자 6자리입니다.");
        }
        input("code").set_value("");
        json!({"step":"code","code":code})
    };
    authenticate(args);
}
fn cancel_google() {
    spawn_local(async {
        let _ = api::call("google_cancel", json!({})).await;
    });
}
fn authenticate(args: Value) {
    let google = args["step"] == "google";
    busy(true);
    visible("google-cancel", google);
    if google {
        input("password").set_value("");
        label(
            "login-desc",
            "기본 브라우저에서 본인의 Google 계정을 선택하세요.",
        );
    }
    notice("login-error", "");
    spawn_local(async move {
        let reply = api::call("sign_in", json!({"input":args})).await;
        busy(false);
        visible("google-cancel", false);
        if google {
            label("login-desc", "초대받은 계정으로 로그인하세요.");
        }
        match reply {
            Ok(data) if data["team"] == true => team::render(data),
            Ok(data) if data["officer"] == true => officer_screen(&data),
            Ok(data) if data["totp_required"] == true => second_factor(true),
            Ok(data) => match decode(data) {
                Some(live) => session(Some(Account::Server(Box::new(live)))),
                None => notice(
                    "login-error",
                    "임기와 권한 정보를 확인할 수 없습니다. 다시 로그인하세요.",
                ),
            },
            Err(s) if s == "TEAM_EXPIRED" => team::expired_ticket(),
            Err(s) if team::active() => notice("login-error", &s),
            Err(s) => {
                notice("login-error", &s);
                focus(if google {
                    "google-login"
                } else if !by("officer-claim").hidden() {
                    "office-code"
                } else if by("second-factor").hidden() {
                    "password"
                } else {
                    "code"
                });
            }
        }
    });
}

// Discard late replies even if the next user happens to open the same room.
fn invalidate() -> u64 {
    let id = REQUEST.get().wrapping_add(1);
    REQUEST.set(id);
    id
}
fn decode(data: Value) -> Option<Live> {
    let space: Workspace = serde_json::from_value(data).ok()?;
    space.consistent().then(|| Live::new(space))
}
fn expired() {
    session(None);
    notice(
        "login-error",
        "세션이 만료되었거나 임기 권한이 변경됐습니다. 다시 로그인해 주세요.",
    );
}
fn navigate(page: usize, section: Option<usize>) {
    navigate_then(page, section, None);
}
fn navigate_then(page: usize, section: Option<usize>, follow: Option<Read>) {
    open_page(page, section, follow, false);
}
fn open_page(page: usize, section: Option<usize>, follow: Option<Read>, files: bool) {
    alerts::close();
    if !VIEW.with_borrow(|s| s.as_ref().is_some_and(|v| v.account.allows(page))) {
        return;
    }
    if reviews::leaving(&format!("page-{page}")) {
        return;
    }
    invalidate();
    dialog().close();
    change(true, |v| {
        v.navigate_to(page, section, files);
        if !wide() {
            v.panel = false;
        }
    });
    read_then(None, follow);
}
fn read(detail: Option<Read>) {
    read_then(detail, None);
}
fn read_then(detail: Option<Read>, follow: Option<Read>) {
    if VIEW.with_borrow(|s| s.as_ref().is_some_and(View::room_picker)) {
        return;
    }
    if VIEW.with_borrow(|s| s.as_ref().is_some_and(|v| v.page == 0)) {
        hub::load();
        return;
    }
    if calendar::active() {
        calendar::load();
        return;
    }
    if chat::active() {
        change(true, |_| {});
        chat::refresh();
        return;
    }
    if files::active() {
        files::load();
        return;
    }
    if budgets::active() {
        budgets::load(false);
        return;
    }
    if reviews::active() {
        reviews::load_list();
        return;
    }
    let next = VIEW.with_borrow_mut(|s| {
        let v = s.as_mut()?;
        let Account::Server(a) = &mut v.account else {
            return None;
        };
        let request = detail.or_else(|| a.request(v.page, v.sub, v.tab))?;
        let term = a.space.profile.member.term_id;
        if matches!(request, Read::Record { .. }) {
            v.panel = true;
        }
        a.start(request.clone());
        render(v, true);
        Some((term, request))
    });
    let Some((term, request)) = next else {
        return;
    };
    let id = invalidate();
    spawn_local(async move {
        let result = api::call("read_workspace", json!({"termId":term,"request":request})).await;
        if REQUEST.get() != id {
            return;
        }
        match result.as_ref().err().map(String::as_str) {
            Some("SESSION_EXPIRED") => {
                expired();
                return;
            }
            Some("ACCESS_REVOKED") => {
                reload(term, false);
                return;
            }
            _ => {}
        }
        let parsed = result
            .and_then(|value| {
                serde_json::from_value(value).map_err(|_| "응답을 읽을 수 없습니다.".to_owned())
            })
            .map_err(|e| {
                if e == "OFFLINE_MISS" {
                    "이 기기에서 열어 보지 않은 기록입니다. 연결 후 다시 열어 주세요.".to_owned()
                } else {
                    e
                }
            });
        change(true, |v| {
            if let Account::Server(a) = &mut v.account {
                a.finish(parsed);
            }
        });
        // The two reads share a request generation. Opening the detail before
        // the list finishes would discard the list response.
        if let Some(detail) = follow {
            read(Some(detail));
        }
    });
}

fn reload(term: TermId, preserve: bool) {
    if BUSY.get() {
        return;
    }
    let before = VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        let a = v.account.live()?;
        let member = a.space.profile.member;
        let current = preserve && term == member.term_id;
        Some((
            member,
            if current { v.page } else { 0 },
            a.space.rooms.get(v.sub).map(|r| r.id),
            v.tab,
        ))
    });
    let Some((member, page, room, tab)) = before else {
        return;
    };
    // Remove the previous screen before requesting a different scope.
    session(None);
    busy(true);
    visible("entrance", false);
    visible("switching", true);
    let id = invalidate();
    spawn_local(async move {
        let result = api::call("reload_workspace", json!({"termId":term})).await;
        if REQUEST.get() != id {
            return;
        }
        busy(false);
        visible("switching", false);
        match result {
            Ok(data) => {
                let Some(a) = decode(data) else {
                    expired();
                    return;
                };
                let new = a.space.profile.member;
                if new.term_id != term
                    || new.user_id != member.user_id
                    || new.org_id != member.org_id
                {
                    expired();
                    return;
                }
                let index = a.space.rooms.iter().position(|r| Some(r.id) == room);
                session(Some(Account::Server(Box::new(a))));
                if page != 0 {
                    change(true, |v| {
                        v.navigate(page);
                        v.select_room(index, tab);
                    });
                    read(None);
                }
            }
            Err(s) if s == "SESSION_EXPIRED" || s == "ACCESS_REVOKED" => expired(),
            Err(s) => {
                session(None);
                notice("login-error", &format!("{s} 다시 로그인해 주세요."));
            }
        }
    });
}

fn live_action(id: &str) -> bool {
    let Some(term) = VIEW.with_borrow(|s| {
        s.as_ref()?
            .account
            .live()
            .map(|a| a.space.profile.member.term_id)
    }) else {
        return false;
    };
    if BUSY.get() {
        return !matches!(
            id,
            "minimize" | "close" | "maximize" | "dismiss" | "warning"
        );
    }
    if alerts::handle(id) {
        return true;
    }
    if rules::handle(id) || hub::handle(id) || settings::handle(id, term) {
        return true;
    }
    if calendar::handle(id)
        || chat::handle(id)
        || files::handle(id)
        || opening::handle(id)
        || closing::handle(id)
        || bank::handle(id)
        || ledger::handle(id)
        || budgets::handle(id)
    {
        return true;
    }
    if matches!(id, "reload" | "retry-read" | "refresh-account") {
        reload(term, true);
        return true;
    }
    if id == "next" || id == "previous" {
        change(false, |v| {
            if let Account::Server(a) = &mut v.account {
                if id == "previous" {
                    a.pages.pop();
                } else if let Some(Response::Records {
                    next_cursor: Some(c),
                    ..
                }) = &a.data
                {
                    a.pages.push(*c);
                }
            }
        });
        read(None);
        return true;
    }
    let Some((key, n)) = id.rsplit_once('-') else {
        return false;
    };
    let Ok(i) = n.parse::<usize>() else {
        return false;
    };
    match key {
        "room" | "found" | "origin" => navigate(2, Some(i)),
        "term" => {
            let item =
                VIEW.with_borrow(|s| Some(s.as_ref()?.account.live()?.space.terms.get(i)?.term_id));
            if let Some(t) = item {
                reload(t, t == term);
            }
        }
        "kind" | "roomtab" => {
            change(false, |v| {
                if key == "kind" {
                    v.sub = i;
                    if let Account::Server(a) = &mut v.account {
                        a.pages.clear();
                    }
                } else {
                    v.tab = i;
                    if let Account::Server(a) = &mut v.account {
                        a.files = Default::default();
                        if i == 0 {
                            v.panel = false;
                        }
                    }
                }
                if !wide() {
                    v.panel = false;
                }
            });
            read(None);
        }
        "document" => {
            let item = VIEW.with_borrow(|s| {
                let Response::Records { records, .. } =
                    s.as_ref()?.account.live()?.data.as_ref()?
                else {
                    return None;
                };
                Some(records.get(i)?.id)
            });
            if let Some(id) = item {
                read(Some(Read::Record { id }));
            }
        }
        _ => return false,
    }
    true
}

fn popup(title: &str, body: String) {
    label("dialog-title", title);
    by("dialog-body").set_inner_html(&body);
    if !dialog().open() {
        let _ = dialog().show_modal();
    }
}
fn search() {
    hub::start_search();
    VIEW.with_borrow(|s| {
        if let Some(v) = s {
            popup("검색", v.search_body());
            focus("query");
        }
    });
}

fn window_action(action: &'static str) {
    if cfg!(feature = "mobile") || !api::desktop() {
        return;
    }
    spawn_local(async move {
        match api::call("window_action", json!({"action":action})).await {
            Ok(value) => {
                let max = value == true;
                class("shell", "maximized", max);
                let title = if max { "이전 크기로" } else { "최대화" };
                attr("maximize", "title", title);
                attr("maximize", "aria-label", title);
                by("maximize").set_inner_html(&icon(if max { "restore" } else { "max" }));
            }
            Err(s) => notice("warning", &s),
        }
    });
}

fn show_account() {
    VIEW.with_borrow(|s| {
        if let Some(v) = s {
            popup(
                if v.account.demo() {
                    "한지우 · 체험 계정"
                } else {
                    "내 계정"
                },
                v.account_body(),
            );
        }
    });
}
fn logout() {
    invalidate();
    if BUSY.get() {
        return;
    }
    if VIEW.with_borrow(|s| s.as_ref().is_some_and(|v| v.account.demo())) {
        session(None);
        return;
    }
    busy(true);
    spawn_local(async {
        let result = api::call("sign_out", json!({})).await;
        busy(false);
        match result {
            Ok(_) => session(None),
            Err(e) if e == "LOCAL_LOGOUT" => {
                session(None);
                notice(
                    "login-error",
                    "이 기기에서 로그아웃했습니다. 서버에 연결되지 않아 세션 종료는 확인하지 못했습니다.",
                );
            }
            Err(_) => notice(
                "warning",
                "로그아웃에 실패했습니다. 연결을 확인하고 다시 시도해 주세요.",
            ),
        }
    });
}
#[cfg(feature = "mobile")]
fn phone_action(id: &str) -> bool {
    let Some((page, picker, files, demo)) = VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        Some((v.page, v.room_picker(), v.tab == 1, v.account.demo()))
    }) else {
        return false;
    };
    match id {
        "m-files" => open_page(2, None, None, true),
        "m-back" if page == 2 && !picker => open_page(2, None, None, files),
        "m-back" => navigate(crate::mobile::MORE, None),
        "m-bell" => action("bell"),
        "m-unlock" if demo => {
            popup("기기 인증 연습",r#"<p id="m-auth-result" role="status">기기에서 본인을 확인하고 있습니다.</p><p>실제 결재 요청은 보내지 않습니다.</p>"#.into());
            spawn_local(async {
                let data = api::call("practice_unlock", json!({}))
                    .await
                    .unwrap_or_default();
                if dialog().open() && document().get_element_by_id("m-auth-result").is_some() {
                    label(
                        "m-auth-result",
                        match data["status"].as_str() {
                            Some("verified") => {
                                "본인 확인을 마쳤습니다. 실제 승인 시에는 다시 인증합니다."
                            }
                            Some("cancelled") => "본인 확인을 취소했습니다.",
                            _ => {
                                "기기에서 본인을 확인할 수 없습니다. 화면 잠금을 설정한 뒤 다시 시도하세요."
                            }
                        },
                    );
                }
            });
        }
        "m-tasks" if demo => popup("할 일", crate::mobile::sample_tasks()),
        "m-tasks" => action("hb-tasks"),
        _ if demo && page == 0 && id.starts_with("m-event-") => {
            change(true, |v| {
                v.navigate(3);
                if let Some(d) = &mut v.demo_calendar {
                    d.day = d.today;
                    d.selected = id[8..].parse().ok();
                    v.panel = true;
                }
            });
        }
        "hide-panel" if page == 3 => {
            calendar::handle("cl-cancel");
        }
        _ if picker && (id.starts_with("room-") || id.starts_with("sub-")) => {
            if let Some((_, n)) = id.split_once('-')
                && let Ok(index) = n.parse()
            {
                open_page(2, Some(index), None, files);
            }
        }
        _ if demo && page == 3 && id.starts_with("cl-") => return calendar::handle(id),
        _ => return false,
    }
    true
}

fn action(id: &str) {
    if precheck::handle(id) || assistant::handle(id) {
        return;
    }
    #[cfg(not(feature = "mobile"))]
    if id.starts_with("la-") {
        local_ai::action(id);
        return;
    }
    if id == "nt-preview" {
        alerts::overlay::preview();
        return;
    }
    if connection::handle(id) {
        return;
    }
    if receipts::handle(id) {
        return;
    }
    if expenses::handle(id) {
        return;
    }
    if reviews::handle(id) {
        return;
    }
    #[cfg(feature = "mobile")]
    if phone_action(id) {
        return;
    }
    if live_action(id) {
        return;
    }
    match id {
        "minimize" => window_action("minimize"),
        "maximize" => window_action("maximize"),
        "close" => window_action("close"),
        "demo" if !BUSY.get() => session(Some(Account::preview())),
        "google-login" if !BUSY.get() && GOOGLE.get() => authenticate(json!({"step":"google"})),
        "google-cancel" => cancel_google(),
        "join-cancel" | "join-confirm" | "join-keep" => team::action(id),
        "back" => {
            if !by("officer").hidden() || team::active() {
                cancel_google();
            }
            second_factor(false);
            focus("password");
        }
        "show-password" => password(input("password").type_() == "password"),
        "brand" => navigate(0, None),
        "go-records" | "all-records" | "quick-records" => navigate(7, None),
        "quick-rules" => change(true, |v| v.navigate(6)),
        "hide-panel" => change(false, |v| v.panel = false),
        "toggle-panel" => {
            assistant::close();
            change(false, |v| v.panel = !v.panel);
        }
        "search-open" => search(),
        "account" | "profile" | "show-account" => show_account(),
        "logout" => logout(),
        "help" => updates::help(),
        "update-check" => updates::refresh(true),
        "bell" => popup(
            "알림",
            format!(
                "<p>검토를 기다리는 서류가 2건 있습니다.</p>{}{}",
                crate::view::entry(0, "hit"),
                crate::view::entry(1, "hit")
            ),
        ),
        "dismiss" => dialog().close(),
        "warning" => notice("warning", ""),
        _ => {
            let Some((kind, num)) = id.rsplit_once('-') else {
                return;
            };
            let Ok(i) = num.parse::<usize>() else { return };
            if dialog().open() {
                dialog().close();
            }
            match kind {
                "jump" | "page" | "goto" => navigate(i, None),
                "sub" => change(true, |v| {
                    if i < v.list().len() {
                        v.sub = i;
                        v.tab = 0;
                        v.selected = None;
                    }
                }),
                "tab" => change(true, |v| {
                    if i < v.tabs().len() {
                        v.tab = i;
                        v.selected = None;
                    }
                }),
                "hit" | "entry" | "event" => change(false, |v| v.select(i, kind == "event")),
                _ => {}
            }
        }
    }
}
fn target(e: &Event) -> Option<Element> {
    e.target()?.dyn_into().ok()
}
fn keyboard(e: Event) {
    let Some(key) = e.dyn_ref::<KeyboardEvent>() else {
        return;
    };
    if dialog().open() {
        hub::keyboard(key);
        return;
    }
    if by("rail").hidden() || key.is_composing() {
        return;
    }
    if key.key() == "Enter"
        && document()
            .active_element()
            .is_some_and(|el| el.id() == "ru-ask")
    {
        if !key.repeat() {
            action("ru-find");
        }
        key.prevent_default();
        return;
    }
    if assistant::keyboard(key) || chat::keyboard(key) {
        return;
    }
    if key.key() == "Escape" {
        if !by("alerts").hidden() {
            alerts::close();
            focus("bell");
            return;
        }
        if calendar::active() {
            calendar::handle("cl-cancel");
            return;
        }
        change(false, |v| v.panel = false);
        return;
    }
    if !(key.ctrl_key() || key.meta_key()) || key.repeat() {
        return;
    }
    match key.key().to_ascii_lowercase().as_str() {
        "n" if calendar::active() => {
            calendar::handle("cl-new");
        }
        "k" => search(),
        "/" if !by("ai-open").hidden() => action("ai-open"),
        "/" => action("toggle-panel"),
        "1" | "2" | "3" | "4" | "5" | "6" | "7" => {
            navigate(usize::from(key.key().as_bytes()[0] - b'1'), None)
        }
        _ => return,
    }
    e.prevent_default();
}

pub fn bind() {
    let doc = document();
    class("shell", "mobile", cfg!(feature = "mobile"));
    connection::bind();
    listen(&dialog(), "close", |_| hub::close());
    settings::bind();
    budgets::bind();
    ledger::bind(&doc);
    bank::bind(&doc);
    opening::bind(&doc);
    expenses::bind(&doc);
    files::bind(&doc);
    chat::bind(&doc);
    calendar::bind(&doc);
    assistant::bind(&doc);
    receipts::bind(&doc);
    reviews::bind(&doc);
    listen(&by("login"), "submit", submit);
    listen(&by("login"), "input", |_| {
        if !BUSY.get() {
            notice("login-error", "");
        }
    });
    listen(&doc, "click", |e| {
        if let Some(b) = target(&e).and_then(|el| el.closest("button").ok().flatten()) {
            action(&b.id());
        }
    });
    listen(&doc, "input", |e| {
        if target(&e).is_some_and(|t| t.id() == "ru-q") {
            rules::search();
        }
        if target(&e).is_some_and(|t| t.id() == "ru-ask") {
            rules::lookup::changed();
        }
        if target(&e).is_some_and(|t| t.id() == "hb-link") {
            hub::search(true);
        }
        if target(&e).is_some_and(|t| t.id() == "query") {
            VIEW.with_borrow(|s| {
                if let Some(v) = s {
                    by("results").set_inner_html(&v.matches(&input("query").value()));
                }
            });
            hub::search(false);
        }
    });
    listen(&doc, "keydown", keyboard);
    listen(&doc, "submit", |e| {
        if target(&e).is_some_and(|t| t.id() == "record-search") {
            e.prevent_default();
            let q = input("record-q").value().trim().to_owned();
            change(false, |v| {
                if let Account::Server(a) = &mut v.account {
                    a.query = q;
                    a.pages.clear();
                }
            });
            read(None);
        }
    });
    if let Ok(Some(media)) = window().match_media("(min-width:1280px)") {
        listen(&media, "change", move |_| {
            if !reviews::active() && !budgets::active() && !chat::active() && !calendar::active() {
                change(false, |v| v.panel = wide());
            }
        });
    }
    if !api::desktop() {
        return;
    }
    if !cfg!(feature = "mobile") {
        visible("window-buttons", true);
        alerts::overlay::bind();
        visible("resize", true);
        for (id, cmd) in [("drag", "drag"), ("resize", "resize")] {
            listen(&by(id), "mousedown", move |e| {
                if let Some(m) = e.dyn_ref::<MouseEvent>().filter(|m| m.button() == 0) {
                    e.prevent_default();
                    window_action(if cmd == "drag" && m.detail() == 2 {
                        "maximize"
                    } else {
                        cmd
                    });
                }
            });
        }
        listen(&window(), "resize", |_| window_action("is_maximized"));
    }
    spawn_local(async move {
        match api::call("window_info", json!({})).await {
            Ok(info) => {
                CONFIGURED.set(info["configured"] == Value::Bool(true));
                updates::configure(&info);
                class(
                    "shell",
                    "local-ai",
                    !cfg!(feature = "mobile") && info["localAi"] == true,
                );
                if CONFIGURED.get() {
                    label("login-desc", "초대받은 계정으로 로그인하세요.");
                }
                class("shell", "glass-window", info["glass"] == Value::Bool(true));
                if CONFIGURED.get() && !cfg!(feature = "mobile") {
                    let enabled =
                        api::call("google_available", json!({})).await == Ok(Value::Bool(true));
                    GOOGLE.set(enabled);
                    visible("google-login", enabled && by("second-factor").hidden());
                }
            }
            Err(s) => notice("warning", &s),
        }
    });
}

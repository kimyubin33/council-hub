use super::*;
use crate::{
    chat::{Document, FileLink, Item, Page},
    view::plain,
};
use core_types::{MessageId, Role, RoomAccess, RoomId, UserId};
use data_encoding::BASE64;
use web_sys::{DragEvent, File, HtmlTextAreaElement};
mod composer;
mod meeting;

#[derive(Default)]
struct State {
    page: Page,
    thread: Page,
    root: Option<MessageId>,
    before: Option<i64>,
    thread_before: Option<i64>,
    query: String,
    through: Option<i64>,
    acknowledged: i64,
    reading_history: bool,
    refresh: u64,
    draft: composer::Draft,
    pending: Option<Item>,
    sending: bool,
}
thread_local! {
    static CHAT:RefCell<State>=RefCell::default();
    static GENERATION:Cell<u64>=const{Cell::new(0)};
}
#[derive(Clone, Copy)]
struct Scope {
    term: TermId,
    room: RoomId,
    user: UserId,
    write: bool,
    read_receipt: bool,
    generation: u64,
}
impl Scope {
    fn valid(self) -> bool {
        GENERATION.get() == self.generation && showing(self.room)
    }
    async fn call(self, request: Value) -> Result<Value, String> {
        api::call(
            "room_chat",
            json!({"termId":self.term,"roomId":self.room,"request":request}),
        )
        .await
    }
    async fn files(self, request: Value) -> Result<Value, String> {
        api::call(
            "room_files",
            json!({"termId":self.term,"roomId":self.room,"request":request}),
        )
        .await
    }
    fn error(self, e: &str) {
        if !self.valid() {
            return;
        }
        match e {
            "OFFLINE_MISS" => status("이 기기에 저장된 대화가 없습니다."),
            "OFFLINE_ONLY" => status("메시지를 보내려면 서버에 연결하세요."),
            "SESSION_EXPIRED" => expired(),
            "ACCESS_REVOKED" => reload(self.term, false),
            "CHAT_MISSING" | "FILE_MISSING" => {
                status("원본을 찾지 못했습니다. 파일이나 답글 대상을 다시 확인하세요.")
            }
            "CHAT_CONFLICT" => {
                status("이미 변경된 메시지입니다. 최신 내용을 확인하세요.");
                refresh();
            }
            "CHAT_INVALID" | "FILE_INVALID" => {
                status("본문, 언급 대상 또는 파일 크기를 확인하세요.")
            }
            "FILE_CONFLICT" => status(
                "같은 이름의 파일이나 저장 공간을 확인하세요. 기존 파일은 ‘방 파일’에서 선택하세요.",
            ),
            _ => status("연결에 실패했습니다. 연결을 확인한 뒤 다시 시도하세요."),
        }
    }
}
fn scope() -> Option<Scope> {
    VIEW.with_borrow(|s| {
        let v = s.as_ref()?;
        if v.page != 2 || v.tab != 0 {
            return None;
        }
        let a = v.account.live()?;
        let room = a.space.rooms.get(v.sub)?;
        let m = a.space.profile.member;
        Some(Scope {
            term: m.term_id,
            room: room.id,
            user: m.user_id,
            write: room.access == RoomAccess::Write,
            read_receipt: !m.archived && m.role != Role::Auditor,
            generation: GENERATION.get(),
        })
    })
}
pub(super) fn showing(room: RoomId) -> bool {
    scope().is_some_and(|s| s.room == room)
}
pub(super) fn active() -> bool {
    scope().is_some()
}
pub(super) fn clear() {
    meeting::clear();
    GENERATION.set(GENERATION.get().wrapping_add(1));
    CHAT.set(State::default());
}
fn exists(id: &str) -> bool {
    document().get_element_by_id(id).is_some()
}
fn status(s: &str) {
    if exists("ch-status") {
        notice("ch-status", s);
    }
}
fn area(id: &str) -> HtmlTextAreaElement {
    by(id).unchecked_into()
}
fn near_end(el: &web_sys::HtmlElement) -> bool {
    el.scroll_height() - el.scroll_top() - el.client_height() < 32
}

pub(super) fn acknowledge() {
    if connection::offline() {
        return;
    }
    let Some(s) = scope() else {
        return;
    };
    if !s.read_receipt
        || !exists("ch-feed")
        || document().hidden()
        || !document().has_focus().unwrap_or(false)
        || dialog().open()
        || !by("alerts").hidden()
        || !near_end(&by("ch-feed"))
    {
        return;
    }
    visible("ch-jump", false);
    let Some((id, seq)) = CHAT.with_borrow_mut(|c| {
        let last = c.page.messages.first()?;
        if c.before.is_some()
            || !c.query.is_empty()
            || last.seq <= c.acknowledged.max(c.page.through)
        {
            return None;
        }
        c.acknowledged = last.seq;
        Some((last.id, last.seq))
    }) else {
        return;
    };
    spawn_local(async move {
        let r = s.call(json!({"action":"seen","id":id})).await;
        if !s.valid() {
            return;
        }
        if let Err(e) = r {
            CHAT.with_borrow_mut(|c| {
                if c.acknowledged == seq {
                    c.acknowledged = 0;
                }
            });
            s.error(&e);
        } else {
            alerts::update_rooms();
        }
    });
}

fn paint(s: Scope, thread: bool, initial: bool, newer: bool) {
    let id = if thread { "ch-thread" } else { "ch-feed" };
    if !exists(id) {
        return;
    }
    let el = by(id);
    let top = el.scroll_top();
    let stick = initial || near_end(&el);
    let html = CHAT.with_borrow(|c| {
        let now = (js_sys::Date::now() / 1000.) as i64;
        let page = if thread { &c.thread } else { &c.page };
        let mark = if thread || !c.query.is_empty() || c.before.is_some() || !s.read_receipt {
            None
        } else {
            c.through
        };
        let mut html = page.html(s.user, s.write, thread, mark, now);
        if thread && c.thread_before.is_some() {
            html += r#"<button id="ct-latest">최근 답글</button>"#;
        }
        html
    });
    el.set_inner_html(&html);
    if stick {
        el.set_scroll_top(el.scroll_height());
    } else {
        el.set_scroll_top(top);
    }
    if !thread {
        CHAT.with_borrow_mut(|c| c.reading_history = !near_end(&el));
        visible(
            "ch-latest",
            CHAT.with_borrow(|c| c.before.is_some() || !c.query.is_empty()),
        );
        if !stick && newer {
            visible("ch-jump", true);
        }
        acknowledge();
    }
}

// Reload only the timeline and thread. Out-of-order responses, late results
// from another room and stale sessions must never replace the current view.
pub(super) fn refresh() {
    let Some(s) = scope() else {
        return;
    };
    if !exists("ch-feed") {
        return;
    }
    meeting::load(s);
    let (revision, q, before, root, older) = CHAT.with_borrow_mut(|c| {
        c.refresh += 1;
        (
            c.refresh,
            (!c.query.is_empty()).then(|| c.query.clone()),
            c.before,
            c.root,
            c.thread_before,
        )
    });
    spawn_local(async move {
        for thread in [false, true] {
            if thread && root.is_none() {
                break;
            }
            let job = if thread {
                json!({"action":"page","thread":root,"before":older})
            } else {
                json!({"action":"page","q":q,"before":before})
            };
            let data = s.call(job).await;
            if !s.valid() || CHAT.with_borrow(|c| c.refresh != revision) {
                return;
            }
            let data = match data {
                Ok(v) => v,
                Err(e) => {
                    s.error(&e);
                    return;
                }
            };
            let Ok(page) = serde_json::from_value::<Page>(data) else {
                status("대화 응답을 읽을 수 없습니다.");
                return;
            };
            if page.messages.iter().any(|m| m.room_id != s.room) {
                return;
            }
            let (initial, newer) = CHAT.with_borrow_mut(|c| {
                if !thread && before.is_none() && q.is_none() {
                    c.through.get_or_insert(page.through);
                }
                let target = if thread { &mut c.thread } else { &mut c.page };
                let initial = target.messages.is_empty();
                let newer =
                    page.messages.first().map(|m| m.seq) > target.messages.first().map(|m| m.seq);
                *target = page;
                (initial, newer)
            });
            paint(s, thread, initial, newer);
        }
    });
}

pub(super) fn found(title: &str) {
    input("ch-q").set_value(title);
    select_page(false, false, true);
}
fn select_page(older: bool, thread: bool, search: bool) {
    CHAT.with_borrow_mut(|c| {
        if thread {
            c.thread_before = if older {
                c.thread.messages.last().map(|m| m.seq)
            } else {
                None
            };
            c.thread = Page::default();
        } else {
            c.before = if older {
                c.page.messages.last().map(|m| m.seq)
            } else {
                None
            };
            if !older {
                if !search {
                    input("ch-q").set_value("");
                }
                c.query = input("ch-q").value().trim().into();
            }
            c.page = Page::default();
        }
    });
    refresh();
}
fn open_thread(s: Scope, item: Item) {
    let root = item.reply_to.unwrap_or(item.id);
    let label = item.parent.clone().unwrap_or_else(|| item.body.clone());
    CHAT.with_borrow_mut(|c| {
        c.root = Some(root);
        c.thread_before = None;
        c.thread = Page::default();
        if s.write && !item.deleted {
            c.draft.reply = Some((root, label));
        }
    });
    change(false, |v| v.panel = true);
    label_thread();
    refresh();
    if s.write {
        composer::tags();
        focus("ch-body");
    }
}
fn label_thread() {
    if exists("ch-thread") {
        label("ch-thread", "답글을 불러오는 중…");
    }
}
fn close_thread() {
    CHAT.with_borrow_mut(|c| {
        c.root = None;
        c.draft.reply = None;
        c.thread = Page::default();
    });
    change(false, |v| v.panel = false);
    composer::tags();
}

fn item_action(s: Scope, op: &str, item: Item) {
    match op {
        "reply" | "thread" | "root" => open_thread(s, item),
        "decision" if s.write && !item.deleted => super::hub::council::message(
            json!({"id":item.id,"room":s.room,"version":item.version,"body":item.body}),
        ),
        "like" if s.write => send_change(
            s,
            json!({"action":"like","id":item.id,"active":!item.liked}),
        ),
        "more" if s.write && item.created_by == s.user => {
            let remove = if item.meeting_id.is_none() {
                r#"<button id="ch-remove">삭제…</button>"#
            } else {
                "<small>회의 중에는 정정만 가능합니다.</small>"
            };
            popup(
                "메시지 수정",
                format!(
                    r#"<div class="ch-dialog"><textarea id="ch-editor" rows="5" maxlength="8000" aria-label="수정할 본문">{}</textarea><div>{remove}<button id="ch-cancel">취소</button><button id="ch-save" class="primary">수정 저장</button></div></div>"#,
                    plain(&item.body)
                ),
            );
            CHAT.with_borrow_mut(|c| c.pending = Some(item));
        }
        "download" => {
            if let Some(f) = item.file {
                spawn_local(async move {
                    let data = s
                        .files(json!({"action":"download","id":f.file_id,"version":f.id}))
                        .await;
                    if !s.valid() {
                        return;
                    }
                    match data {
                        Ok(v) if v["version_id"] == json!(f.id) => {
                            let Ok(bytes) =
                                BASE64.decode(v["data"].as_str().unwrap_or_default().as_bytes())
                            else {
                                status("첨부 파일을 읽지 못했습니다.");
                                return;
                            };
                            if let Err(e) =
                                ledger::save_file(&bytes, "application/octet-stream", &f.name)
                            {
                                status(e);
                            }
                        }
                        Err(e) => s.error(&e),
                        _ => status("첨부 파일이 일치하지 않습니다."),
                    }
                });
            }
        }
        "doc" => {
            if let Some(d) = item.document {
                navigate_then(7, None, Some(Read::Record { id: d.id }));
            }
        }
        _ => {}
    }
}
fn send_change(s: Scope, job: Value) {
    spawn_local(async move {
        let result = s.call(job).await;
        if !s.valid() {
            return;
        }
        if let Err(e) = result {
            s.error(&e);
        } else {
            status("");
            refresh();
        }
    });
}
pub(super) fn handle(id: &str) -> bool {
    let Some(s) = scope() else {
        return false;
    };
    if id.starts_with("mt-") {
        meeting::handle(s, id);
        return true;
    }
    if id == "hide-panel" || id == "toggle-panel" && exists("ch-thread") {
        close_thread();
        return true;
    }
    if !id.starts_with("ch-") && !id.starts_with("ct-") {
        return false;
    }
    match id{
        "ch-find"=>return false,
        "ch-older"|"ch-latest"|"ct-older"|"ct-latest"=>select_page(id.ends_with("older"),id.starts_with("ct-"),false),
        "ch-jump"=>{let el=by("ch-feed");el.set_scroll_top(el.scroll_height());visible("ch-jump",false);acknowledge();}
        "ch-cancel"=>dialog().close(),
        "ch-remove"=>popup("메시지를 삭제할까요?",r#"<p>대화에서 본문을 숨기고 수정·삭제 기록은 보존합니다.</p><button id="ch-cancel">취소</button> <button id="ch-delete">삭제</button>"#.into()),
        "ch-save"|"ch-delete"=>{
            let Some(item)=CHAT.with_borrow_mut(|c|c.pending.take())else{return true;};
            let Some(key)=reviews::request_key()else{return true;};
            let mut body=json!({"version":item.version});
            let action=if id=="ch-save"{body["body"]=json!(area("ch-editor").value());"edit"}else{"delete"};
            dialog().close();
            send_change(s,json!({"action":action,"key":key,"id":item.id,"body":body}));
        }
        _ if composer::handle(s,id)=>{}
        _=>{
            if let Some((op,key))=id[3..].split_once('-')
                && let Ok(key)=key.parse::<MessageId>()
                && let Some(item)=CHAT.with_borrow(|c|{
                    let p=if id.starts_with("ct-"){&c.thread}else{&c.page};
                    p.messages.iter().find(|m|m.id==key).cloned()
                }){item_action(s,op,item);}
        }
    }
    true
}

pub(super) fn keyboard(key: &KeyboardEvent) -> bool {
    let Some(s) = scope() else {
        return false;
    };
    match key.key().as_str() {
        "Escape" if exists("ch-thread") && by("alerts").hidden() => close_thread(),
        "n" | "N" if s.write && (key.ctrl_key() || key.meta_key()) => focus("ch-body"),
        "Enter"
            if s.write
                && !key.shift_key()
                && document()
                    .active_element()
                    .is_some_and(|e| e.id() == "ch-body") =>
        {
            if !key.repeat() {
                composer::send(s);
            }
        }
        _ => return false,
    }
    key.prevent_default();
    true
}
pub(super) fn bind(doc: &web_sys::Document) {
    meeting::bind();
    listen(&window(), "resize", |_| {
        if active() && exists("ch-feed") && !CHAT.with_borrow(|c| c.reading_history) {
            let feed = by("ch-feed");
            feed.set_scroll_top(feed.scroll_height());
            acknowledge();
        }
    });
    listen(doc, "submit", |e| {
        if target(&e).is_some_and(|t| t.id() == "ch-search") {
            e.prevent_default();
            select_page(false, false, true);
        }
    });
    listen(doc, "visibilitychange", |_| acknowledge());
    listen(&dialog(), "close", |_| acknowledge());
    listen(&window(), "focus", |_| acknowledge());
    // Element scroll does not bubble. Capture once for all re-rendered rooms.
    let on_scroll = wasm_bindgen::closure::Closure::wrap(Box::new(|e: Event| {
        if target(&e).is_some_and(|el| el.id() == "ch-feed") {
            if exists("ch-feed") {
                CHAT.with_borrow_mut(|c| c.reading_history = !near_end(&by("ch-feed")));
            }
            acknowledge();
        }
    }) as Box<dyn FnMut(Event)>);
    let _ = doc.add_event_listener_with_callback_and_bool(
        "scroll",
        on_scroll.as_ref().unchecked_ref(),
        true,
    );
    on_scroll.forget();
    composer::bind(doc);
}

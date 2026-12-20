//! A channel exists only after an online login. Never pass URLs, bearer
//! tokens, database paths or cache keys through the WebView boundary.
use super::*;
use client_core::Cache;
#[cfg(test)]
mod tests;
use reqwest::{Method, Response as HttpResponse};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const MISS: &str = "OFFLINE_MISS";
const BLOCKED: &str = "OFFLINE_ONLY";
const LOCAL: &str = "LOCAL_STORAGE_ERROR";
const MAX_VIEWS: usize = 96;
const REFRESH_LIMIT: usize = 12;
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

struct Entry {
    url: Url,
    slot: u64,
    sequence: u64,
}
#[derive(Default)]
struct Store {
    cache: Option<Cache>,
    pages: VecDeque<Entry>,
    sequence: u64,
    offline: bool,
    denied: bool,
    checking: bool,
    recovered: bool,
    last: Option<i64>,
    count: usize,
    drafts: usize,
    generation: u64,
    last_probe: Option<Instant>,
}
impl Store {
    fn status(&mut self) -> Value {
        json!({"offline":self.offline,"reconnected":std::mem::take(&mut self.recovered),
            "saved_at":self.last,"entries":self.pages.len(),"synced":self.count,
            "drafts":self.drafts,"available":self.cache.is_some(),"checking":self.checking})
    }
    fn invalidate(&mut self) {
        self.denied = true;
        self.cache = None;
        self.pages.clear();
        self.generation += 1;
    }
    async fn cached(&mut self, url: &Url) -> Result<HttpResponse, &'static str> {
        let slot = self.pages.iter().find(|e| e.url == *url).ok_or(MISS)?.slot;
        let (stamp, data) = self
            .cache
            .as_mut()
            .ok_or(MISS)?
            .read(slot)
            .await
            .map_err(|_| LOCAL)?
            .ok_or(MISS)?;
        self.last = Some(stamp);
        Ok(HttpResponse::from(http::Response::new(data)))
    }
    async fn forget(&mut self, url: &Url) {
        if let Some(i) = self.pages.iter().position(|p| p.url == *url)
            && let Some(entry) = self.pages.remove(i)
            && let Some(cache) = &mut self.cache
        {
            let _ = cache.remove(entry.slot).await;
        }
    }
    async fn save(&mut self, url: Url, sequence: u64, data: &[u8]) {
        if self
            .pages
            .iter()
            .any(|p| p.url == url && p.sequence > sequence)
        {
            return;
        }
        self.forget(&url).await;
        if self.pages.len() >= MAX_VIEWS
            && let Some(old) = self.pages.pop_front()
            && let Some(cache) = &mut self.cache
        {
            let _ = cache.remove(old.slot).await;
        }
        if let Some(cache) = &mut self.cache
            && cache.store(sequence, now(), data).await.is_ok()
        {
            self.pages.push_back(Entry {
                url,
                slot: sequence,
                sequence,
            });
        }
    }
}
pub(super) struct Channel {
    rights: Value,
    store: Mutex<Store>,
}
fn rights(w: &Workspace) -> Value {
    let mut rooms = w
        .rooms
        .iter()
        .map(|r| {
            (
                r.id.to_string(),
                json!([r.kind, r.department_id, r.access, r.actions]),
            )
        })
        .collect::<Vec<_>>();
    rooms.sort_by(|a, b| a.0.cmp(&b.0));
    json!([
        w.profile.member,
        w.profile.read_only,
        w.profile.menus,
        rooms
    ])
}
impl Channel {
    pub(super) async fn open(space: &Workspace) -> Arc<Self> {
        Arc::new(Self {
            rights: rights(space),
            store: Mutex::new(Store {
                cache: Cache::open().await.ok(),
                ..Default::default()
            }),
        })
    }
    pub(super) async fn is_offline(&self) -> bool {
        self.store.lock().await.offline
    }
    pub(super) fn same_access(&self, space: &Workspace) -> bool {
        self.rights == rights(space)
    }
    pub(super) async fn request(
        &self,
        builder: RequestBuilder,
        allow_cache: bool,
    ) -> Result<HttpResponse, &'static str> {
        let (client, req) = builder.build_split();
        let req = req.map_err(|_| BAD_DATA)?;
        let url = req.url().clone();
        let cacheable = allow_cache && req.method() == Method::GET;
        let (seq, generation) = {
            let mut state = self.store.lock().await;
            if state.denied {
                return Err(REVOKED);
            }
            if state.offline {
                return if cacheable {
                    state.cached(&url).await
                } else {
                    Err(BLOCKED)
                };
            }
            state.sequence += 1;
            (state.sequence, state.generation)
        };
        let result = client.execute(req).await;
        let mut state = self.store.lock().await;
        if state.denied {
            return Err(REVOKED);
        }
        if state.generation != generation {
            return Err("SYNC_CHANGED");
        }
        let response = match result {
            Err(e) if e.is_connect() || e.is_timeout() || e.is_request() => {
                state.offline = true;
                state.last_probe = None;
                if cacheable {
                    return state.cached(&url).await;
                }
                // A lost write response is ambiguous. Let the existing caller
                // preserve its idempotency key. Never enqueue or replay a write.
                return Err(NETWORK);
            }
            Err(_) => return Err(NETWORK),
            Ok(r) => r,
        };
        match response.status() {
            StatusCode::UNAUTHORIZED if !url.path().ends_with("/auth/security") => {
                state.invalidate();
                return Err(EXPIRED);
            }
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                state.forget(&url).await;
                if response.status() == StatusCode::FORBIDDEN && cacheable {
                    state.invalidate();
                }
            }
            StatusCode::OK if cacheable => {
                drop(state);
                let bytes = response.bytes().await.map_err(|_| BAD_DATA)?;
                let mut state = self.store.lock().await;
                if state.denied {
                    return Err(REVOKED);
                }
                if state.generation != generation {
                    return Err("SYNC_CHANGED");
                }
                state.save(url, seq, &bytes).await;
                return Ok(HttpResponse::from(http::Response::new(bytes)));
            }
            _ => {}
        }
        Ok(response)
    }
    // Refresh recent successful reads only after rechecking the term and
    // grants. Old responses are not merged into a new permission scope.
    async fn probe(
        &self,
        server: &Server,
        token: &str,
        user: UserId,
        term: TermId,
        force: bool,
    ) -> Result<Value, &'static str> {
        let (was_offline, urls) = {
            let mut s = self.store.lock().await;
            if s.denied {
                return Err(REVOKED);
            }
            let wait = if s.offline { 5 } else { 30 };
            if s.checking || (!force && s.last_probe.is_some_and(|t| t.elapsed().as_secs() < wait))
            {
                return Ok(s.status());
            }
            s.checking = true;
            s.last_probe = Some(Instant::now());
            (
                s.offline,
                if s.offline {
                    s.pages
                        .iter()
                        .rev()
                        .take(REFRESH_LIMIT)
                        .map(|p| p.url.clone())
                        .collect()
                } else {
                    Vec::new()
                },
            )
        };
        let checked = server.workspace(token, user, Some(term)).await;
        let mut s = self.store.lock().await;
        s.checking = false;
        if s.denied {
            return Err(REVOKED);
        }
        let space = match checked {
            Err(EXPIRED | REVOKED) => {
                s.invalidate();
                return Err(REVOKED);
            }
            Err(BAD_DATA) => {
                s.invalidate();
                return Err(REVOKED);
            }
            Err(_) => {
                s.offline = true;
                return Ok(s.status());
            }
            Ok(v) => v,
        };
        if rights(&space) != self.rights {
            s.invalidate();
            return Err(REVOKED);
        }
        if !s.offline || !was_offline {
            return Ok(s.status());
        }
        s.checking = true;
        let generation = s.generation;
        drop(s);
        let mut pages = Vec::new();
        let mut revoked = false;
        let mut lost = false;
        for url in urls {
            if !url.as_str().starts_with(&format!("{}/", server.root)) {
                continue;
            }
            let response = server.http.get(url.clone()).bearer_auth(token).send().await;
            match response {
                Ok(r) if r.status() == StatusCode::OK => {
                    if let Ok(bytes) = r.bytes().await {
                        pages.push((url, bytes));
                    }
                }
                Ok(r) if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                    revoked = true;
                    break;
                }
                Err(_) => {
                    lost = true;
                    break;
                }
                _ => {}
            }
        }
        let mut s = self.store.lock().await;
        s.checking = false;
        if revoked || s.denied {
            s.invalidate();
            return Err(REVOKED);
        }
        if generation != s.generation || lost {
            return Ok(s.status());
        }
        s.generation += 1;
        s.pages.clear();
        if let Some(cache) = &mut s.cache {
            let _ = cache.clear_pages().await;
        }
        for (url, bytes) in pages.into_iter().rev() {
            s.sequence += 1;
            let seq = s.sequence;
            s.save(url, seq, &bytes).await;
        }
        s.count = s.pages.len();
        s.offline = false;
        s.recovered = true;
        s.last = None;
        Ok(s.status())
    }
}
impl Credentials {
    pub(super) fn channel(&self) -> Result<Arc<Channel>, &'static str> {
        self.cache.clone().ok_or(EXPIRED)
    }
}
#[tauri::command]
pub async fn connection(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    force: bool,
) -> Result<Value, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let (channel, token, user) = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        (
            state.channel()?,
            state.token.clone().ok_or(EXPIRED)?,
            state.user.ok_or(EXPIRED)?,
        )
    };
    let status = channel.probe(server, &token, user, term_id, force).await;
    let current = login.session.lock().await.channel()?;
    if !Arc::ptr_eq(&current, &channel) {
        return Err(REVOKED);
    }
    status
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DraftCall {
    List,
    Save {
        key: String,
        kind: String,
        title: String,
        body: String,
        department_id: Option<core_types::DepartmentId>,
        id: Option<DocumentId>,
        revision: i64,
        pending: Option<Value>,
    },
    Delete {
        key: String,
    },
}
#[tauri::command]
pub async fn local_drafts(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    request: DraftCall,
) -> Result<Value, &'static str> {
    let state = login.session.lock().await;
    if state.term != Some(term_id) {
        return Err(REVOKED);
    }
    let ch = state.channel()?;
    if ch.rights[1] != false
        || !ch.rights[2]
            .as_array()
            .is_some_and(|m| m.iter().any(|k| k == "reviews"))
    {
        return Err(REVOKED);
    }
    let mut s = ch.store.lock().await;
    if s.denied {
        return Err(REVOKED);
    }
    let cache = s.cache.as_mut().ok_or(LOCAL)?;
    match request {
        DraftCall::List => {}
        DraftCall::Delete { key } => cache.delete_draft(&key).await.map_err(|_| LOCAL)?,
        DraftCall::Save {
            key,
            kind,
            title,
            body,
            department_id,
            id,
            revision,
            pending,
        } => {
            if !matches!(kind.as_str(), "plan" | "letter" | "other")
                || title.chars().count() > 200
                || body.chars().count() > 20000
                || revision < 0
            {
                return Err(BAD_DATA);
            }
            // Only a user-initiated retry of an ambiguous draft save may use
            // this exact original body and key. Never accept a decision here.
            if let Some(ref retry) = pending {
                let r: DocumentCall =
                    serde_json::from_value(retry.clone()).map_err(|_| BAD_DATA)?;
                if !matches!(
                    (r.action, id),
                    (Operation::Create, None) | (Operation::Edit, Some(_))
                ) || r.id != id
                    || r.body.is_none()
                    || !r
                        .key
                        .as_deref()
                        .is_some_and(|k| k.len() == 32 && k.bytes().all(|c| c.is_ascii_hexdigit()))
                {
                    return Err(BAD_DATA);
                }
            }
            let value = json!({"kind":kind,"draft":{"title":title,"body":body,"department_id":department_id},"id":id,"revision":revision,"pending":pending});
            cache
                .save_draft(&key, now(), &value)
                .await
                .map_err(|e| match e {
                    client_core::Error::Limit => "LOCAL_LIMIT",
                    _ => LOCAL,
                })?;
        }
    }
    let drafts = cache.drafts().await.map_err(|_| LOCAL)?;
    s.drafts = drafts.len();
    Ok(json!({"items":drafts}))
}

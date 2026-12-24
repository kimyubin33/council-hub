//! Both Tauri hosts keep the bearer token and second-factor challenge here.
//! Neither crosses the WebView boundary or persists to disk.
pub mod assistant;
pub mod calendar;
pub mod chat;
pub mod files;
#[cfg(not(target_os = "android"))]
pub mod google;
pub mod hub;
pub mod notifications;
pub mod offline;
#[cfg(not(target_os = "android"))]
pub mod team;
use core_types::{
    DocumentId, OrgId, TermId, UserId,
    workspace::{Profile, Read, Response, Rooms, Terms, Workspace},
};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::Mutex;

struct Server {
    root: String,
    org: OrgId,
    http: Client,
}

#[derive(Default)]
struct Credentials {
    #[cfg(target_os = "android")]
    push_token: Option<String>,
    cache: Option<std::sync::Arc<offline::Channel>>,
    stream: notifications::Stream,
    challenge: Option<String>,
    #[cfg(not(target_os = "android"))]
    enrollment: Option<String>,
    #[cfg(not(target_os = "android"))]
    team: Option<String>,
    token: Option<String>,
    user: Option<UserId>,
    term: Option<TermId>,
}

pub struct Login {
    server: Option<Server>,
    session: Mutex<Credentials>,
}

fn origin(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let local = matches!(url.host_str()?, "127.0.0.1" | "localhost" | "[::1]");
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

impl Server {
    fn from_env() -> Option<Self> {
        #[cfg(not(target_os = "android"))]
        let (org, url) = (
            std::env::var("COUNCIL_ORG_ID").ok()?,
            std::env::var("COUNCIL_SERVER_URL").ok()?,
        );
        #[cfg(target_os = "android")]
        let (org, url) = (
            option_env!("COUNCIL_ANDROID_ORG_ID")?.to_owned(),
            option_env!("COUNCIL_ANDROID_SERVER_URL")?.to_owned(),
        );
        let org = org.parse().ok()?;
        let root = origin(&url)?;
        if cfg!(target_os = "android") && !root.starts_with("https://") {
            return None;
        }
        let http = Client::builder();
        #[cfg(all(target_os = "android", debug_assertions))]
        let http = match crate::trial::tls().ok()? {
            Some(tls) => http.use_preconfigured_tls(tls),
            None => http,
        };
        let http = http
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .ok()?;
        Some(Self {
            root: format!("{root}/api/v1"),
            org,
            http,
        })
    }

    fn get(&self, path: &str, token: &str) -> RequestBuilder {
        self.http
            .get(format!("{}/{}", self.root, path))
            .bearer_auth(token)
    }

    async fn workspace(
        &self,
        token: &str,
        user: UserId,
        requested: Option<TermId>,
    ) -> Result<Workspace, &'static str> {
        let Terms { terms } = fetch(self.get("terms", token)).await?;
        let selected = match requested {
            Some(id) => terms.iter().find(|t| t.term_id == id),
            None => terms.iter().find(|t| !t.archived).or_else(|| terms.first()),
        }
        .ok_or(REVOKED)?
        .term_id;
        let profile: Profile = fetch(self.get("me", token).query(&[("term_id", selected)])).await?;
        if profile.member.org_id != self.org
            || profile.member.user_id != user
            || profile.member.term_id != selected
        {
            return Err(BAD_DATA);
        }
        let rooms = if profile.menus.iter().any(|m| m == "rooms") {
            let result: Rooms =
                fetch(self.get("rooms", token).query(&[("term_id", selected)])).await?;
            result.rooms
        } else {
            Vec::new()
        };
        let space = Workspace {
            terms,
            profile,
            rooms,
        };
        space.consistent().then_some(space).ok_or(BAD_DATA)
    }

    async fn revoke(&self, token: &str) -> Result<(), &'static str> {
        let response = self
            .http
            .post(format!("{}/auth/logout", self.root))
            .bearer_auth(token)
            .json(&json!({}))
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if response.status().is_success() || response.status() == StatusCode::UNAUTHORIZED {
            Ok(())
        } else {
            Err(NETWORK)
        }
    }
}

const NETWORK: &str = "서버에 연결할 수 없습니다. 연결 상태를 확인해 주세요.";
const BAD_DATA: &str = "서버 응답을 확인할 수 없습니다.";
const EXPIRED: &str = "SESSION_EXPIRED";
const REVOKED: &str = "ACCESS_REVOKED";

async fn fetch<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, &'static str> {
    let reply = request.send().await.map_err(|_| NETWORK)?;
    decode(reply).await
}
async fn decode<T: serde::de::DeserializeOwned>(
    reply: reqwest::Response,
) -> Result<T, &'static str> {
    match reply.status() {
        StatusCode::OK => reply.json().await.map_err(|_| BAD_DATA),
        StatusCode::UNAUTHORIZED => Err(EXPIRED),
        // The server also hides inaccessible terms and rooms behind a 404.
        // Discard the old workspace before rechecking the current grants.
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err(REVOKED),
        StatusCode::BAD_REQUEST => Err("검색어나 선택한 항목을 확인하세요."),
        _ => Err(NETWORK),
    }
}

#[tauri::command]
pub async fn reload_workspace(
    _app: tauri::AppHandle,
    login: tauri::State<'_, Login>,
    term_id: TermId,
) -> Result<Workspace, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let mut state = login.session.lock().await;
    let prior = state.cache.take();
    #[cfg(target_os = "android")]
    if state.term != Some(term_id) {
        state.push_token = None;
        crate::device::clear(&_app).await;
    }
    state.term = None;
    state.stream = notifications::Stream::default();
    let result = server
        .workspace(
            state.token.as_deref().ok_or(EXPIRED)?,
            state.user.ok_or(EXPIRED)?,
            Some(term_id),
        )
        .await;
    match result {
        Ok(space) => {
            state.term = Some(term_id);
            state.cache = Some(match prior {
                Some(ch) if ch.same_access(&space) && !ch.is_offline().await => ch,
                _ => offline::Channel::open(&space).await,
            });
            Ok(space)
        }
        Err(err) => {
            // Refresh errors return the UI to sign-in. Keep an unreachable
            // token only for a logout retry before the next authentication.
            if err == EXPIRED
                || server
                    .revoke(state.token.as_deref().ok_or(EXPIRED)?)
                    .await
                    .is_ok()
            {
                *state = Credentials::default();
            }
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn read_workspace(
    login: tauri::State<'_, Login>,
    term_id: TermId,
    request: Read,
) -> Result<Response, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    let (token, channel) = {
        let state = login.session.lock().await;
        if state.term != Some(term_id) {
            return Err(REVOKED);
        }
        (state.token.clone().ok_or(EXPIRED)?, state.channel()?)
    };
    let query = match &request {
        Read::Messages { room_id } => server.get(&format!("rooms/{room_id}/messages"), &token),
        Read::Files { room_id } => server.get(&format!("rooms/{room_id}/files"), &token),
        Read::Record { id } => server.get(&format!("records/{id}"), &token),
        Read::Records { q, kind, cursor } => {
            let mut query = server.get("records", &token);
            if !q.is_empty() {
                query = query.query(&[("q", q)]);
            }
            if let Some(k) = kind {
                query = query.query(&[("kind", k)]);
            }
            if let Some(c) = cursor {
                query = query.query(&[("cursor", c)]);
            }
            query
        }
    };
    let data: Response = decode(
        channel
            .request(query.query(&[("term_id", term_id)]), true)
            .await?,
    )
    .await?;
    if !data.matches(&request) {
        return Err(BAD_DATA);
    }
    let state = login.session.lock().await;
    if state.term != Some(term_id) || state.token.as_ref() != Some(&token) {
        return Err(REVOKED);
    }
    Ok(data)
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Openings,
    OpenLedger,
    Closings,
    CloseMonth,
    Settlement,
    Archive,
    Bank,
    BankDetail,
    ImportBank,
    MatchBank,
    Ledger,
    LedgerEntry,
    VerifyLedger,
    Reverse,
    Evidence,
    Expenses,
    SubmitExpense,
    Quote,
    Budgets,
    BudgetLine,
    ProposeBudget,
    Settings,
    Propose,
    List,
    Detail,
    Create,
    Edit,
    Precheck,
    Submit,
    Approve,
    Reject,
    Comment,
    Department,
    Revise,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Evidence {
    Queue {},
    Expense { expense_id: core_types::ExpenseId },
    Upload { expense_id: core_types::ExpenseId },
    Settle { expense_id: core_types::ExpenseId },
    Finalize { expense_id: core_types::ExpenseId },
    Original { receipt_id: core_types::ReceiptId },
    Deliver { receipt_id: core_types::ReceiptId },
    Confirm { receipt_id: core_types::ReceiptId },
    Mismatch { receipt_id: core_types::ReceiptId },
    Exclude { receipt_id: core_types::ReceiptId },
    Lost { receipt_id: core_types::ReceiptId },
    Bind {},
    Sample {},
    Inspect {},
}
impl Evidence {
    fn read(&self) -> bool {
        matches!(
            self,
            Self::Queue {} | Self::Expense { .. } | Self::Original { .. }
        )
    }
    fn path(&self) -> String {
        match self {
            Self::Queue {} => "receipts".into(),
            Self::Expense { expense_id } | Self::Upload { expense_id } => {
                format!("expenses/{expense_id}/receipts")
            }
            Self::Settle { expense_id } => format!("expenses/{expense_id}/settlement"),
            Self::Finalize { expense_id } => format!("expenses/{expense_id}/finalize"),
            Self::Original { receipt_id } => format!("receipts/{receipt_id}"),
            Self::Deliver { receipt_id } => format!("receipts/{receipt_id}/submit-original"),
            Self::Confirm { receipt_id } => format!("receipts/{receipt_id}/confirm-original"),
            Self::Mismatch { receipt_id } => format!("receipts/{receipt_id}/mismatch"),
            Self::Exclude { receipt_id } => format!("receipts/{receipt_id}/exclude"),
            Self::Lost { receipt_id } => format!("receipts/{receipt_id}/lost-report"),
            Self::Bind {} => "binders".into(),
            Self::Sample {} => "inspections".into(),
            Self::Inspect {} => "inspections/result".into(),
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum ReportFormat {
    Json,
    Pdf,
    Xlsx,
    Public,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ReportRange {
    from: String,
    to: String,
    format: ReportFormat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentCall {
    action: Operation,
    month: Option<String>,
    range: Option<ReportRange>,
    statement_id: Option<core_types::StatementId>,
    entry_id: Option<core_types::JournalEntryId>,
    evidence: Option<Evidence>,
    id: Option<DocumentId>,
    line_id: Option<core_types::BudgetLineId>,
    version: Option<core_types::DocumentVersionId>,
    body: Option<Value>,
    key: Option<String>,
}

impl DocumentCall {
    // The WebView cannot choose a host, a raw path, an HTTP method or auth headers.
    fn request(
        &self,
        server: &Server,
        term: TermId,
        token: &str,
    ) -> Result<RequestBuilder, &'static str> {
        use Operation::*;
        use reqwest::Method;
        if cfg!(target_os = "android")
            && matches!(
                self.action,
                OpenLedger
                    | CloseMonth
                    | Bank
                    | BankDetail
                    | ImportBank
                    | MatchBank
                    | Reverse
                    | Propose
                    | ProposeBudget
            )
        {
            return Err("이 작업은 데스크톱에서 진행하세요.");
        }
        if self.evidence.is_some() != matches!(self.action, Evidence) {
            return Err(BAD_DATA);
        }
        let (method, suffix) = match self.action {
            Openings | Closings | Settlement | Archive => (Method::GET, ""),
            OpenLedger | CloseMonth => (Method::POST, ""),
            Bank | BankDetail => (Method::GET, ""),
            ImportBank | MatchBank => (Method::POST, ""),
            Ledger | LedgerEntry | VerifyLedger => (Method::GET, ""),
            Reverse => (Method::POST, ""),
            Evidence => (
                if self.evidence.as_ref().ok_or(BAD_DATA)?.read() {
                    Method::GET
                } else {
                    Method::POST
                },
                "",
            ),
            List | Detail | Settings | Budgets | BudgetLine | Expenses | Quote => (Method::GET, ""),
            Propose | ProposeBudget => (Method::POST, "/changes"),
            Create | SubmitExpense => (Method::POST, ""),
            Edit => (Method::PATCH, ""),
            Department => (Method::PATCH, "/department"),
            Precheck => (Method::POST, "/precheck"),
            Submit => (Method::POST, "/submit"),
            Revise => (Method::POST, "/revise"),
            Approve => (Method::POST, "/approve"),
            Reject => (Method::POST, "/reject"),
            Comment => (Method::POST, "/comments"),
        };
        if self.line_id.is_some() != matches!(self.action, BudgetLine)
            || (self.month.is_some() && !matches!(self.action, Closings))
            || self.range.is_some() != matches!(self.action, Settlement)
            || self.statement_id.is_some() != matches!(self.action, BankDetail | MatchBank)
            || self.entry_id.is_some() != matches!(self.action, LedgerEntry)
            || self.version.is_some() != matches!(self.action, Quote)
        {
            return Err(BAD_DATA);
        }
        let path = match (self.action, self.id) {
            (Openings | OpenLedger, None) => "openings".into(),
            (Openings | OpenLedger, Some(_)) => return Err(BAD_DATA),
            (Closings | CloseMonth, None) => "closings".into(),
            (Archive, Some(id)) => format!("closings/{id}/archive"),
            (Settlement, None) => "reports/settlement".into(),
            (Closings | CloseMonth | Settlement, Some(_)) => return Err(BAD_DATA),
            (Bank | ImportBank, None) => "bank-statements".into(),
            (BankDetail, None) => format!("reconciliations/{}", self.statement_id.ok_or(BAD_DATA)?),
            (MatchBank, None) => format!(
                "reconciliations/{}/match",
                self.statement_id.ok_or(BAD_DATA)?
            ),
            (Bank | ImportBank | BankDetail | MatchBank, Some(_)) => return Err(BAD_DATA),
            (Ledger, None) => "ledger".into(),
            (LedgerEntry, None) => format!("ledger/{}", self.entry_id.ok_or(BAD_DATA)?),
            (VerifyLedger, None) => "ledger/verify".into(),
            (Reverse, None) => "ledger/reversals".into(),
            (Ledger | LedgerEntry | VerifyLedger | Reverse, Some(_)) => return Err(BAD_DATA),
            (Evidence, None) => self.evidence.as_ref().ok_or(BAD_DATA)?.path(),
            (Evidence, Some(_)) => return Err(BAD_DATA),
            (Expenses | SubmitExpense, None) => "expenses".into(),
            (Expenses | SubmitExpense, Some(_)) => return Err(BAD_DATA),
            (Quote, Some(id)) => format!("documents/{id}/quotes/{}", self.version.ok_or(BAD_DATA)?),
            (Budgets | ProposeBudget, None) => format!("budgets{suffix}"),
            (BudgetLine, None) => format!("budget-lines/{}", self.line_id.ok_or(BAD_DATA)?),
            (Budgets | ProposeBudget | BudgetLine, Some(_)) => return Err(BAD_DATA),
            (Settings | Propose, None) => format!("settings{suffix}"),
            (List | Create, None) => "documents".to_owned(),
            (List | Create | Settings | Propose, _) | (_, None) => return Err(BAD_DATA),
            (_, Some(id)) => format!("documents/{id}{suffix}"),
        };
        let mut r = server
            .http
            .request(method, format!("{}/{path}", server.root))
            .bearer_auth(token)
            .query(&[("term_id", term)]);
        if let Some(month) = &self.month {
            r = r.query(&[("month", month)]);
        }
        if let Some(range) = &self.range {
            r = r.query(range);
        }
        if matches!(
            self.action,
            Quote
                | SubmitExpense
                | Evidence
                | VerifyLedger
                | Reverse
                | ImportBank
                | MatchBank
                | Closings
                | CloseMonth
                | Openings
                | OpenLedger
                | Archive
                | Settlement
                | Approve
        ) {
            r = r.timeout(Duration::from_secs(90));
        }
        if !matches!(
            self.action,
            List | Detail
                | Closings
                | Openings
                | Archive
                | Settlement
                | Bank
                | BankDetail
                | Precheck
                | Settings
                | Budgets
                | BudgetLine
                | Expenses
                | Quote
                | Ledger
                | LedgerEntry
                | VerifyLedger
        ) && !self.evidence.as_ref().is_some_and(|op| op.read())
        {
            let key = self
                .key
                .as_ref()
                .filter(|k| k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or(BAD_DATA)?;
            r = r.header("Idempotency-Key", key).json(
                self.body
                    .as_ref()
                    .filter(|b| b.is_object())
                    .ok_or(BAD_DATA)?,
            );
        } else if self.key.is_some() || self.body.is_some() {
            return Err(BAD_DATA);
        }
        Ok(r)
    }
}

#[tauri::command]
pub async fn documents(
    _app: tauri::AppHandle,
    login: tauri::State<'_, Login>,
    term_id: TermId,
    request: DocumentCall,
) -> Result<Value, &'static str> {
    let server = login.server.as_ref().ok_or(EXPIRED)?;
    // A term switch or logout must wait for an outstanding write.
    let state = login.session.lock().await;
    if state.term != Some(term_id) {
        return Err(REVOKED);
    }
    let builder = request.request(server, term_id, state.token.as_deref().ok_or(EXPIRED)?)?;
    #[cfg(target_os = "android")]
    if matches!(request.action, Operation::Approve) {
        // Keep this exact request and authenticated session locked until the OS
        // answers. Retries go through the same challenge, including IPC calls.
        crate::device::approve(&_app).await?;
    }
    let allowed = matches!(
        request.action,
        Operation::List
            | Operation::Detail
            | Operation::Budgets
            | Operation::Expenses
            | Operation::Ledger
            | Operation::LedgerEntry
            | Operation::Closings
            | Operation::Openings
            | Operation::Bank
    ) || matches!(
        request.evidence,
        Some(Evidence::Expense { .. } | Evidence::Queue {})
    );
    let response = state
        .channel()?
        .request(builder, allowed)
        .await
        .map_err(|e| {
            if e == NETWORK && matches!(request.action, Operation::Create | Operation::Edit) {
                "DRAFT_UNCERTAIN"
            } else {
                e
            }
        })?;
    match response.status() {
        StatusCode::OK => {
            let magic: Option<&[u8]> = match (&request.action, &request.range) {
                (Operation::Archive, _) => Some(b"PK\x03\x04"),
                (_, Some(range)) => match range.format {
                    ReportFormat::Json => None,
                    ReportFormat::Xlsx => Some(b"PK\x03\x04"),
                    ReportFormat::Pdf | ReportFormat::Public => Some(b"%PDF-"),
                },
                _ => None,
            };
            if let Some(header) = magic {
                let bytes = response.bytes().await.map_err(|_| NETWORK)?;
                if !bytes.starts_with(header) {
                    return Err(BAD_DATA);
                }
                return Ok(json!({"data":data_encoding::BASE64.encode(&bytes)}));
            }
            let data: Value = response.json().await.map_err(|_| {
                // The server may have committed before the body was interrupted.
                if matches!(request.action, Operation::Create | Operation::Edit) {
                    "DRAFT_UNCERTAIN"
                } else {
                    BAD_DATA
                }
            })?;
            let valid = match request.action {
                Operation::Closings => data["checks"].is_object() && data["history"].is_array(),
                Operation::Openings => {
                    data["opened"].is_boolean() && data["can_request"].is_boolean()
                }
                Operation::Settlement => data["receipts"].is_array() && data["lines"].is_array(),
                Operation::Bank => data["months"].is_array() && data["cashier"].is_boolean(),
                Operation::BankDetail => {
                    data["id"] == json!(request.statement_id)
                        && data["rows"].is_array()
                        && data["links"].is_array()
                }
                Operation::MatchBank => {
                    data["id"] == json!(request.statement_id) && data["revision"].is_number()
                }
                Operation::ImportBank => {
                    serde_json::from_value::<core_types::StatementId>(data["id"].clone()).is_ok()
                }
                Operation::Ledger => data["rows"].is_array() && data["today"].is_string(),
                Operation::LedgerEntry => {
                    data["id"] == json!(request.entry_id) && data["lines"].is_array()
                }
                Operation::VerifyLedger => data["ok"].is_boolean(),
                Operation::Reverse => {
                    serde_json::from_value::<core_types::JournalEntryId>(data["id"].clone()).is_ok()
                }
                Operation::Evidence => data.is_object(),
                Operation::Expenses => data["requests"].is_array() && data["lines"].is_array(),
                Operation::Quote => {
                    data["id"] == json!(request.id)
                        && data["version"] == json!(request.version)
                        && data["data"].is_string()
                        && data["name"].is_string()
                }
                Operation::SubmitExpense => {
                    serde_json::from_value::<DocumentId>(data["id"].clone()).is_ok()
                        && serde_json::from_value::<core_types::ExpenseId>(
                            data["expense_id"].clone(),
                        )
                        .is_ok()
                }
                Operation::Budgets => {
                    data["periods"].as_array().is_some_and(|p| p.len() == 2)
                        && data["departments"].is_array()
                }
                Operation::BudgetLine => {
                    data["id"] == json!(request.line_id) && data["entries"].is_array()
                }
                Operation::Settings => data["settings"].is_array() && data["changes"].is_array(),
                Operation::List => data["documents"].is_array(),
                Operation::Precheck => data["ready"].is_boolean() && data["revision"].is_i64(),
                Operation::Create
                | Operation::CloseMonth
                | Operation::OpenLedger
                | Operation::Comment
                | Operation::Propose
                | Operation::ProposeBudget => {
                    serde_json::from_value::<DocumentId>(data["id"].clone()).is_ok()
                }
                _ => data["id"] == json!(request.id),
            };
            valid.then_some(data).ok_or(BAD_DATA)
        }
        StatusCode::UNAUTHORIZED => Err(EXPIRED),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err(REVOKED),
        StatusCode::CONFLICT => Err("DOCUMENT_CONFLICT"),
        StatusCode::UNPROCESSABLE_ENTITY => Err("BUDGET_EXCEEDED"),
        StatusCode::BAD_REQUEST => Err("INVALID_DOCUMENT"),
        _ => Err(NETWORK),
    }
}

impl Login {
    pub fn from_env() -> Self {
        Self {
            server: Server::from_env(),
            session: Mutex::default(),
        }
    }
    pub fn configured(&self) -> bool {
        self.server.is_some()
    }
}

async fn send(request: RequestBuilder, google: bool, officer: bool) -> Result<Value, &'static str> {
    let reply = request.send().await.map_err(|_| NETWORK)?;
    match reply.status() {
        StatusCode::OK => reply.json().await.map_err(|_| BAD_DATA),
        StatusCode::FORBIDDEN if officer => {
            Err("등록을 진행할 수 없습니다. 5회 실패했다면 15분 뒤 다시 로그인하세요.")
        }
        StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST if officer => Err(
            "입력한 정보와 유효 시간을 확인하세요. 등록이 중단됐다면 같은 Google 계정으로 다시 로그인하세요.",
        ),
        StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST if google => Err(
            "등록 대상이거나 연결된 Google 계정인지 확인하세요. 임원은 등록 기한이 지났다면 담당자에게 재발급을 요청하세요.",
        ),
        StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST => {
            Err("로그인 정보를 확인해 주세요. 반복해서 실패하면 계정이 일시적으로 잠깁니다.")
        }
        StatusCode::FORBIDDEN => Err("이 임기에 접근할 수 없습니다."),
        _ => Err(NETWORK),
    }
}

#[derive(Deserialize)]
#[serde(tag = "step", rename_all = "lowercase", deny_unknown_fields)]
pub enum Input {
    #[cfg(not(target_os = "android"))]
    Google,
    #[cfg(not(target_os = "android"))]
    Team {
        request: team::Request,
    },
    #[cfg(not(target_os = "android"))]
    Officer {
        code: String,
        password: Option<String>,
        consent: bool,
    },
    Password {
        email: String,
        password: String,
    },
    Code {
        code: String,
    },
}

#[tauri::command]
pub async fn sign_in(
    window: tauri::Window,
    _app: tauri::AppHandle,
    login: tauri::State<'_, Login>,
    input: Input,
) -> Result<Value, &'static str> {
    if window.label() != "main" {
        return Err(EXPIRED);
    }
    let server = login
        .server
        .as_ref()
        .ok_or("시험 서버와 조직을 먼저 설정해 주세요.")?;
    let mut state = login.session.lock().await;
    if let Some(token) = &state.token {
        server.revoke(token).await?;
        *state = Credentials::default();
    }
    #[cfg(not(target_os = "android"))]
    let via_google = matches!(input, Input::Google);
    #[cfg(target_os = "android")]
    let via_google = false;
    #[cfg(not(target_os = "android"))]
    let officer = matches!(input, Input::Officer { .. })
        || (matches!(input, Input::Code { .. }) && state.enrollment.is_some());
    #[cfg(target_os = "android")]
    let officer = false;
    #[cfg(not(target_os = "android"))]
    if !officer {
        state.enrollment = None;
    }
    #[cfg(not(target_os = "android"))]
    let joining = matches!(input, Input::Team { .. });
    #[cfg(not(target_os = "android"))]
    if !joining {
        state.team = None;
    }
    let request = match input {
        #[cfg(not(target_os = "android"))]
        Input::Team { request } => {
            request.build(server, state.team.as_deref().ok_or("TEAM_EXPIRED")?)
        }
        #[cfg(not(target_os = "android"))]
        Input::Google => {
            state.challenge = None;
            google::authorize(server, None).await?
        }
        #[cfg(not(target_os = "android"))]
        Input::Officer {
            code,
            password,
            consent,
        } => {
            let enrollment = state.enrollment.as_deref().ok_or(EXPIRED)?;
            server.http.post(format!("{}/enrollment/officer-code",server.root))
                .json(&json!({"enrollment":enrollment,"code":code,"password":password,"consent":consent}))
        }
        #[cfg(not(target_os = "android"))]
        Input::Code { code } if officer => {
            let enrollment = state.enrollment.as_deref().ok_or(EXPIRED)?;
            server
                .http
                .post(format!("{}/enrollment/totp/confirm", server.root))
                .json(&json!({"enrollment":enrollment,"code":code}))
        }
        Input::Password { email, password } => {
            #[cfg(target_os = "android")]
            crate::device::clear(&_app).await;
            state.challenge = None;
            let name = if cfg!(target_os = "android") {
                "학생회 Android"
            } else {
                "학생회 데스크톱"
            };
            server.http.post(format!("{}/auth/login",server.root)).json(&json!({
                "org_id":server.org, "device_name":name, "email":email.trim(), "password":password
            }))
        }
        Input::Code { code } => {
            let challenge = state.challenge.as_ref().ok_or("다시 로그인해 주세요.")?;
            server
                .http
                .post(format!("{}/auth/totp", server.root))
                .json(&json!({"challenge":challenge,"code":code}))
        }
    };
    #[cfg(target_os = "android")]
    let response = send(request, via_google, officer).await?;
    #[cfg(not(target_os = "android"))]
    let response = if joining {
        team::send(request).await?
    } else {
        send(request, via_google, officer).await?
    };
    #[cfg(not(target_os = "android"))]
    if response["team"] == true && (via_google || joining) {
        state.challenge = None;
        return team::screen(&mut state, response);
    }
    #[cfg(not(target_os = "android"))]
    {
        state.team = None;
    }
    #[cfg(not(target_os = "android"))]
    if response["officer"] == true && (via_google || officer) {
        state.challenge = None;
        state.enrollment = Some(response["enrollment"].as_str().ok_or(BAD_DATA)?.to_owned());
        let mut screen = json!({"officer":true,"role":response["role"],"term":response["term"],
            "expires_in":response["expires_in"],"password_required":response["password_required"],"code_required":response["code_required"]});
        if response["code_required"] == false {
            let start = server
                .http
                .post(format!("{}/enrollment/totp/start", server.root))
                .json(&json!({"enrollment":state.enrollment}));
            let setup = send(start, false, true).await?;
            if setup["officer_totp"] != true {
                return Err(BAD_DATA);
            }
            screen["expires_in"] = setup["expires_in"].clone();
            if let Some(uri) = setup["uri"].as_str() {
                screen["setup_key"] = json!(google::setup_key(uri)?);
            }
        }
        return Ok(screen);
    }
    #[cfg(not(target_os = "android"))]
    {
        state.enrollment = None;
    }
    if response["totp_required"] == true {
        state.challenge = Some(response["challenge"].as_str().ok_or(BAD_DATA)?.to_owned());
        return Ok(json!({"totp_required":true}));
    }
    state.challenge = None;
    let token = response["token"].as_str().ok_or(BAD_DATA)?;
    let user = serde_json::from_value(response["user_id"].clone()).map_err(|_| BAD_DATA)?;
    match server.workspace(token, user, None).await {
        Ok(space) => {
            state.cache = Some(offline::Channel::open(&space).await);
            state.user = Some(user);
            state.token = Some(token.to_owned());
            state.term = Some(space.profile.member.term_id);
            Ok(json!(space))
        }
        Err(err) => {
            if server.revoke(token).await.is_err() {
                state.token = Some(token.to_owned());
            }
            Err(match err {
                EXPIRED | REVOKED => "임기 권한이 변경됐습니다. 다시 로그인해 주세요.",
                _ => err,
            })
        }
    }
}

#[tauri::command]
pub async fn sign_out(
    _app: tauri::AppHandle,
    login: tauri::State<'_, Login>,
) -> Result<(), &'static str> {
    let mut state = login.session.lock().await;
    #[cfg(target_os = "android")]
    crate::device::clear(&_app).await;
    // An unreachable server must never keep this device unlocked.
    let token = state.token.take();
    *state = Credentials::default();
    drop(state);
    if let (Some(server), Some(token)) = (&login.server, token) {
        server.revoke(&token).await.map_err(|_| "LOCAL_LOGOUT")?;
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn device_push(
    app: tauri::AppHandle,
    login: tauri::State<'_, Login>,
    term_id: TermId,
    ask: bool,
) -> Result<String, &'static str> {
    {
        let server = login.server.as_ref().ok_or(EXPIRED)?;
        let user = {
            let state = login.session.lock().await;
            if state.term != Some(term_id) {
                return Err(REVOKED);
            }
            state.user.ok_or(EXPIRED)?
        };
        let result = crate::device::invoke(&app, "registration", json!({"ask":ask})).await?;
        let mut state = login.session.lock().await;
        if state.term != Some(term_id) || state.user != Some(user) {
            return Err(REVOKED);
        }
        let Some(token) = result["token"].as_str() else {
            if result["status"] == "denied" {
                state.push_token = None;
                crate::device::clear(&app).await;
            }
            return Ok(result["status"].as_str().unwrap_or("unavailable").into());
        };
        if !ask && state.push_token.as_deref() == Some(token) {
            return Ok("active".into());
        }
        let data: Value = fetch(
            server
                .http
                .put(format!("{}/push-device", server.root))
                .query(&[("term_id", term_id)])
                .bearer_auth(state.token.as_deref().ok_or(EXPIRED)?)
                .json(&json!({"token":token})),
        )
        .await?;
        if data["enabled"] != true {
            return Ok("server".into());
        }
        let binding = data["binding"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(BAD_DATA)?;
        crate::device::invoke(&app, "bind", json!({"binding":binding})).await?;
        state.push_token = Some(token.into());
        Ok("active".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_document_routes_require_retry_keys_and_typed_ids() {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let id = DocumentId::generate();
        for (action, method, tail) in [
            ("list", "GET", "".to_owned()),
            ("create", "POST", "".to_owned()),
            ("detail", "GET", format!("/{id}")),
            ("edit", "PATCH", format!("/{id}")),
            ("precheck", "POST", format!("/{id}/precheck")),
            ("department", "PATCH", format!("/{id}/department")),
            ("comment", "POST", format!("/{id}/comments")),
            ("approve", "POST", format!("/{id}/approve")),
            ("reject", "POST", format!("/{id}/reject")),
            ("revise", "POST", format!("/{id}/revise")),
            ("submit", "POST", format!("/{id}/submit")),
        ] {
            let mut call = json!({"action":action,"id":(!tail.is_empty()).then_some(id)});
            let write = method != "GET" && action != "precheck";
            if write {
                let Ok(incomplete) = serde_json::from_value::<DocumentCall>(call.clone()) else {
                    unreachable!()
                };
                assert!(incomplete.request(&server, term, "test").is_err());
                call["key"] = json!("0123456789abcdef".repeat(2));
                call["body"] = json!({"revision":1});
            }
            let Ok(command) = serde_json::from_value::<DocumentCall>(call) else {
                unreachable!()
            };
            let Ok(builder) = command.request(&server, term, "test") else {
                unreachable!()
            };
            let Ok(request) = builder.build() else {
                unreachable!()
            };
            assert_eq!(request.method().as_str(), method);
            assert_eq!(
                request.url().as_str(),
                format!("http://localhost/api/v1/documents{tail}?term_id={term}")
            );
            assert_eq!(request.headers().contains_key("idempotency-key"), write);
            assert!(request.headers().contains_key("authorization"));
        }
        for input in [
            json!({"action":"edit","id":"../auth"}),
            json!({"action":"list","url":"https://other.test"}),
            json!({"action":"role"}),
        ] {
            assert!(serde_json::from_value::<DocumentCall>(input).is_err());
        }
    }
    #[test]
    fn settings_can_only_be_read_or_proposed() {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let mut request = DocumentCall {
            action: Operation::Settings,
            statement_id: None,
            month: None,
            range: None,
            entry_id: None,
            evidence: None,
            version: None,
            line_id: None,
            id: None,
            body: None,
            key: None,
        };
        let Ok(Ok(list)) = request
            .request(&server, term, "test")
            .map(RequestBuilder::build)
        else {
            unreachable!()
        };
        assert_eq!(list.method(), "GET");
        assert_eq!(list.url().path(), "/api/v1/settings");
        request.action = Operation::Propose;
        assert!(request.request(&server, term, "test").is_err());
        request.body = Some(json!({"key":"session_days","value":7,"revision":0,"reason":"시험"}));
        request.key = Some("a".repeat(32));
        let Ok(Ok(send)) = request
            .request(&server, term, "test")
            .map(RequestBuilder::build)
        else {
            unreachable!()
        };
        assert_eq!(send.method(), "POST");
        assert_eq!(
            send.url().as_str(),
            format!("http://localhost/api/v1/settings/changes?term_id={term}")
        );
        assert!(send.headers().contains_key("idempotency-key"));
        request.id = Some(DocumentId::generate());
        assert!(request.request(&server, term, "test").is_err());
    }
    #[test]
    fn budget_routes_keep_line_ids_separate_and_require_a_key_for_submission()
    -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let mut request = DocumentCall {
            action: Operation::Budgets,
            statement_id: None,
            month: None,
            range: None,
            entry_id: None,
            evidence: None,
            version: None,
            id: None,
            line_id: None,
            body: None,
            key: None,
        };
        let build = |r: &DocumentCall| {
            r.request(&server, term, "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        assert_eq!(build(&request)?.url().path(), "/api/v1/budgets");
        let id = core_types::BudgetLineId::generate();
        request.line_id = Some(id);
        assert!(build(&request).is_err());
        request.action = Operation::BudgetLine;
        assert_eq!(
            build(&request)?.url().path(),
            format!("/api/v1/budget-lines/{id}")
        );
        request.body = Some(json!({}));
        assert!(build(&request).is_err());
        request.line_id = None;
        request.action = Operation::ProposeBudget;
        assert!(build(&request).is_err());
        request.key = Some("a".repeat(32));
        let post = build(&request)?;
        assert_eq!(post.method(), "POST");
        assert_eq!(post.url().path(), "/api/v1/budgets/changes");
        assert!(post.headers().contains_key("idempotency-key"));
        Ok(())
    }

    #[test]
    fn closing_paths_limit_methods_ranges_and_identifiers() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let build = |v: Value| {
            serde_json::from_value::<DocumentCall>(v)
                .map_err(|_| BAD_DATA)?
                .request(&server, TermId::generate(), "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let id = DocumentId::generate();
        assert_eq!(
            build(json!({"action":"archive","id":id}))?.url().path(),
            format!("/api/v1/closings/{id}/archive")
        );
        assert!(build(json!({"action":"archive"})).is_err());
        assert!(build(json!({"action":"close_month","body":{}})).is_err());
        assert!(build(json!({"action":"closings","id":id})).is_err());
        let mut job = json!({"action":"settlement","range":{"from":"2020-02-01","to":"2020-02-29","format":"public"}});
        assert!(build(job.clone())?.url().as_str().contains("format=public"));
        job["range"]["format"] = json!("raw");
        assert!(build(job).is_err());
        Ok(())
    }

    #[test]
    fn opening_requests_are_scoped_and_require_a_key() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let build = |v: Value| {
            serde_json::from_value::<DocumentCall>(v)
                .map_err(|_| BAD_DATA)?
                .request(&server, TermId::generate(), "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        assert_eq!(
            build(json!({"action":"openings"}))?.url().path(),
            "/api/v1/openings"
        );
        assert!(build(json!({"action":"open_ledger","body":{}})).is_err());
        assert_eq!(
            build(json!({"action":"open_ledger","key":"b".repeat(32),"body":{}}))?.method(),
            "POST"
        );
        assert!(build(json!({"action":"openings","id":DocumentId::generate()})).is_err());
        Ok(())
    }
    #[test]
    fn typed_bank_paths_require_a_key_and_the_correct_id() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let build = |v: Value| {
            serde_json::from_value::<DocumentCall>(v)
                .map_err(|_| BAD_DATA)?
                .request(&server, TermId::generate(), "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let id = core_types::StatementId::generate();
        assert_eq!(
            build(json!({"action":"bank"}))?.url().path(),
            "/api/v1/bank-statements"
        );
        assert_eq!(
            build(json!({"action":"bank_detail","statement_id":id}))?
                .url()
                .path(),
            format!("/api/v1/reconciliations/{id}")
        );
        assert!(build(json!({"action":"bank","statement_id":id})).is_err());
        assert!(build(json!({"action":"bank_detail","statement_id":"../other"})).is_err());
        assert!(build(json!({"action":"import_bank","body":{}})).is_err());
        let post =
            build(json!({"action":"match_bank","statement_id":id,"body":{},"key":"a".repeat(32)}))?;
        assert_eq!(post.method(), "POST");
        assert_eq!(
            post.url().path(),
            format!("/api/v1/reconciliations/{id}/match")
        );
        Ok(())
    }

    #[test]
    fn typed_ledger_paths_and_write_keys() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let build = |data: Value| {
            serde_json::from_value::<DocumentCall>(data)
                .map_err(|_| BAD_DATA)?
                .request(&server, term, "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let id = core_types::JournalEntryId::generate();
        let get = build(json!({"action":"ledger_entry","entry_id":id}))?;
        assert_eq!(get.url().path(), format!("/api/v1/ledger/{id}"));
        assert_eq!(get.method(), "GET");
        assert!(build(json!({"action":"ledger_entry","entry_id":"../admin"})).is_err());
        assert!(build(json!({"action":"ledger","entry_id":id})).is_err());
        assert_eq!(
            build(json!({"action":"verify_ledger"}))?.url().path(),
            "/api/v1/ledger/verify"
        );
        assert!(build(json!({"action":"verify_ledger","body":{}})).is_err());
        assert!(build(json!({"action":"reverse","body":{}})).is_err());
        let post = build(json!({"action":"reverse","key":"a".repeat(32),"body":{"entry_id":id}}))?;
        assert_eq!(post.method(), "POST");
        assert_eq!(post.url().path(), "/api/v1/ledger/reversals");
        Ok(())
    }
    #[test]
    fn evidence_routes_require_the_right_ids_and_mutation_key() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let route = |data: Value| {
            serde_json::from_value::<DocumentCall>(data)
                .map_err(|_| BAD_DATA)?
                .request(&server, term, "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let id = core_types::ReceiptId::generate();
        let mut data = json!({"action":"evidence","evidence":{"op":"original","receipt_id":id}});
        let get = route(data.clone())?;
        assert_eq!(get.method(), "GET");
        assert_eq!(get.url().path(), format!("/api/v1/receipts/{id}"));
        data["evidence"]["op"] = json!("confirm");
        assert!(route(data.clone()).is_err());
        data["key"] = json!("a".repeat(32));
        data["body"] = json!({});
        let post = route(data.clone())?;
        assert_eq!(post.method(), "POST");
        assert_eq!(
            post.url().path(),
            format!("/api/v1/receipts/{id}/confirm-original")
        );
        data["evidence"]["receipt_id"] = json!("../admin");
        assert!(route(data).is_err());
        Ok(())
    }
    #[test]
    fn expense_actions_bind_a_quote_to_one_document_version() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let build = |r: &DocumentCall| {
            r.request(&server, term, "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let mut r = DocumentCall {
            action: Operation::Expenses,
            statement_id: None,
            month: None,
            range: None,
            entry_id: None,
            evidence: None,
            id: None,
            version: None,
            line_id: None,
            body: None,
            key: None,
        };
        assert_eq!(build(&r)?.url().path(), "/api/v1/expenses");
        r.action = Operation::Quote;
        assert!(build(&r).is_err());
        let id = DocumentId::generate();
        r.id = Some(id);
        assert!(build(&r).is_err());
        let v = core_types::DocumentVersionId::generate();
        r.version = Some(v);
        assert_eq!(
            build(&r)?.url().path(),
            format!("/api/v1/documents/{id}/quotes/{v}")
        );
        r.action = Operation::SubmitExpense;
        r.id = None;
        r.key = Some("a".repeat(32));
        r.body = Some(json!({}));
        assert!(build(&r).is_err());
        r.version = None;
        assert_eq!(build(&r)?.method(), "POST");
        Ok(())
    }
    #[test]
    fn expense_retries_forward_one_unchanged_key_and_body() -> Result<(), &'static str> {
        let server = Server {
            http: Client::new(),
            root: "http://localhost/api/v1".into(),
            org: OrgId::generate(),
        };
        let term = TermId::generate();
        let build = |job: &Value| {
            serde_json::from_value::<DocumentCall>(job.clone())
                .map_err(|_| BAD_DATA)?
                .request(&server, term, "test")?
                .build()
                .map_err(|_| BAD_DATA)
        };
        let jobs = [
            json!({"action":"submit_expense","body":{"total":"60000","title":"행사 물품"}}),
            json!({"action":"approve","id":DocumentId::generate(),"body":{"target":{"round":1}}}),
            json!({"action":"evidence","evidence":{"op":"finalize","expense_id":core_types::ExpenseId::generate()},"body":{}}),
        ];
        for (index, mut job) in jobs.into_iter().enumerate() {
            assert!(build(&job).is_err());
            let key = format!("{:032x}", index + 10);
            job["key"] = json!(key);
            let first = build(&job)?;
            let retry = build(&job)?;
            assert_eq!(first.url(), retry.url());
            for request in [first, retry] {
                assert_eq!(request.method(), "POST");
                let keys = request.headers().get_all("Idempotency-Key");
                assert_eq!(keys.iter().count(), 1);
                assert_eq!(request.headers()["Idempotency-Key"], key.as_str());
                let bytes = request.body().and_then(|b| b.as_bytes()).ok_or(BAD_DATA)?;
                assert_eq!(
                    serde_json::from_slice::<Value>(bytes).map_err(|_| BAD_DATA)?,
                    job["body"]
                );
            }
        }
        Ok(())
    }
    #[test]
    fn credentials_only_go_to_configured_origins() {
        for good in [
            "http://127.0.0.1:3000",
            "http://[::1]:3000",
            "https://council.example.test/",
        ] {
            assert!(origin(good).is_some());
        }
        for bad in [
            "http://other.test",
            "http://localhost.example.test",
            "https://name@host",
            "https://host/login",
            "https://host/?server=other",
            "file:///foo",
        ] {
            assert!(origin(bad).is_none());
        }
    }
}

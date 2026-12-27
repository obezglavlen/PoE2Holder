//! Trade live-search WebSocket watcher (port of `Services/LiveSearchManager.swift`).
//!
//! Sync facade over a lazily initialized shared tokio runtime: `start`/`stop`/`clear`
//! return immediately and a background task owns the WebSocket, ping loop and
//! reconnects. Blocking work (token fetch + pricing) runs on `spawn_blocking`.
//!
//! The POESESSID is read once per start from `session_provider`, validated, and kept
//! only in the manager's in-memory state (`Zeroizing<String>`); it is never logged,
//! persisted or returned in status/events, and `clear()` drops (zeroizes) it.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::client::ClientRequestBuilder;
use tokio_tungstenite::tungstenite::error::Error as WsError;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroizing;

use crate::logger::log;
use crate::price_estimator::{PricedResult, PriceEstimator};
use crate::secrets::{validate_poesessid, SecretError, SecretStore, POESESSID_ACCOUNT};
use crate::trade::{TradeClient, TradeError};

/// Recovery limit before giving up ("Live search disconnected.").
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
/// A connection that stayed live this long counts as healthy; retries restart from zero.
const STABLE_CONNECTION: Duration = Duration::from_secs(30);
/// Close codes from GGG's trade live-search socket.
const CLOSE_AUTH_FAILED: u16 = 4001;
const CLOSE_EXPIRED: u16 = 4004;
const CLOSE_POLICY_EXPIRED: u16 = 1008;
const CLOSE_SERVER_RESTART: u16 = 1012;
const CLOSE_RATE_LIMITED: u16 = 1013;
const CLOSE_RATE_LIMITED_ALT: u16 = 4029;
/// Newest live results kept per search.
pub const CAPPED_RESULTS_LIMIT: usize = 100;
/// Live tokens expire in ~10s; fetch immediately and in batches the fetch API accepts.
const FETCH_BATCH_SIZE: usize = 10;
const PING_INTERVAL: Duration = Duration::from_secs(10);
/// Cloudflare's handshake must not hang forever (Swift's dedicated session timeout was 20s).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Fixed origin for the live socket; the URL is always built from this and checked
/// before the session cookie is attached.
const LIVE_WS_ORIGIN: &str = "wss://pathofexile2.com/";
const LIVE_WS_HOST: &str = "pathofexile2.com";
const LIVE_WS_PATH_PREFIX: &str = "/api/trade/live/poe2/";

pub const MISSING_SESSION_MESSAGE: &str =
    "Add your POESESSID in Settings → Account to use live search.";
pub const INVALID_SESSION_MESSAGE: &str =
    "Saved POESESSID is invalid — update it in Settings → Account to use live search.";
pub const INVALID_SEARCH_MESSAGE: &str = "This search can't be watched live.";
pub const INVALID_URL_MESSAGE: &str = "Invalid live search URL.";
pub const AUTH_FAILED_MESSAGE: &str =
    "Live search auth failed — check your POESESSID in Settings → Account.";
pub const HANDSHAKE_FAILED_MESSAGE: &str =
    "Live search auth failed — log in on pathofexile2.com and save its POESESSID in Settings → Account (session may be expired, or Cloudflare blocked the connection).";
pub const DISCONNECTED_MESSAGE: &str = "Live search disconnected.";
pub const RATE_LIMITED_MESSAGE: &str =
    "Live search is rate-limited — wait a few minutes before pressing Retry.";
pub const EXPIRED_MESSAGE: &str = "Live search expired — press Retry to start it again.";

/// Reads the POESESSID from secret storage. Value-free errors only; `Ok(None)` = not configured.
pub type SessionProvider =
    Arc<dyn Fn() -> Result<Option<Zeroizing<String>>, SecretError> + Send + Sync>;

/// Session provider backed by a `SecretStore` (read once per start, never cached outside the manager).
pub fn secret_store_session_provider(store: Arc<dyn SecretStore>) -> SessionProvider {
    Arc::new(move || store.get(POESESSID_ACCOUNT))
}

/// Parsed messages from the trade live-search WebSocket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSearchEvent {
    Authenticated,
    NewListings(Vec<String>),
    Error(String),
    Ignored,
}

pub struct LiveSearchProtocol;

impl LiveSearchProtocol {
    pub fn parse(data: &[u8]) -> LiveSearchEvent {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
            return LiveSearchEvent::Ignored;
        };
        let Some(json) = value.as_object() else {
            return LiveSearchEvent::Ignored;
        };
        if json.get("auth").and_then(serde_json::Value::as_bool) == Some(true) {
            return LiveSearchEvent::Authenticated;
        }
        if let Some(message) = json
            .get("error")
            .and_then(serde_json::Value::as_object)
            .and_then(|error| error.get("message"))
            .and_then(serde_json::Value::as_str)
        {
            return LiveSearchEvent::Error(message.to_string());
        }
        if let Some(token) = json.get("result").and_then(serde_json::Value::as_str) {
            if !token.is_empty() {
                return LiveSearchEvent::NewListings(vec![token.to_string()]);
            }
        }
        if let Some(ids) = json.get("new").and_then(serde_json::Value::as_array) {
            // Swift's `as? [String]` rejects the whole array if any element is not a string.
            if !ids.is_empty() && ids.iter().all(serde_json::Value::is_string) {
                let ids = ids
                    .iter()
                    .filter_map(|id| id.as_str().map(str::to_string))
                    .collect();
                return LiveSearchEvent::NewListings(ids);
            }
        }
        LiveSearchEvent::Ignored
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSearchStatus {
    Idle,
    Connecting,
    Live,
    Failed(String),
}

/// Pinned live-socket URL plus the browser/trade headers (including `Cookie: POESESSID=…`).
pub struct LiveRequest {
    pub url: String,
    pub headers: Vec<(&'static str, Zeroizing<String>)>,
}

impl LiveRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

struct ManagerState {
    status: LiveSearchStatus,
    search_id: Option<String>,
    league: Option<String>,
    new_results: Vec<PricedResult>,
    generation: u64,
    reconnect_attempts: u32,
    live_since: Option<Instant>,
    session: Option<Zeroizing<String>>,
    socket_task: Option<tokio::task::AbortHandle>,
}

impl ManagerState {
    fn new() -> Self {
        Self {
            status: LiveSearchStatus::Idle,
            search_id: None,
            league: None,
            new_results: Vec::new(),
            generation: 0,
            reconnect_attempts: 0,
            live_since: None,
            session: None,
            socket_task: None,
        }
    }
}

struct ManagerShared {
    inner: Mutex<ManagerState>,
    trade_client: Arc<TradeClient>,
    price_estimator: Arc<PriceEstimator>,
    session_provider: SessionProvider,
    connect_override: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ManagerShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, ManagerState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

enum Disconnect {
    /// Handshake got an HTTP response instead of 101 (expired/wrong POESESSID, bad search
    /// id, or a Cloudflare challenge) — Swift's `NSURLErrorBadServerResponse` (-1011).
    HandshakeFailed(String),
    /// Server sent a WebSocket close frame; the code decides whether reconnecting helps.
    Closed { code: Option<u16>, reason: String },
    /// Transport error, close frame or timeout — retry with exponential backoff.
    Other(String),
}

/// Watches a trade search over the live WebSocket, fetches newly listed items and prices them.
/// One manager per live-search entry keeps sockets independent; cloning shares the same state.
#[derive(Clone)]
pub struct LiveSearchManager {
    shared: Arc<ManagerShared>,
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("poe2holder-live-search")
            .build()
            .expect("live search runtime")
    })
}

impl LiveSearchManager {
    pub fn new(
        trade_client: Arc<TradeClient>,
        price_estimator: Arc<PriceEstimator>,
        session_provider: SessionProvider,
    ) -> Self {
        Self::build(trade_client, price_estimator, session_provider, None)
    }

    /// Test seam matching Swift's `connectOverride`: `start` validates the session and marks
    /// the status, then calls the override instead of opening a socket.
    pub fn with_connect_override<F>(
        trade_client: Arc<TradeClient>,
        price_estimator: Arc<PriceEstimator>,
        session_provider: SessionProvider,
        connect_override: F,
    ) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        Self::build(
            trade_client,
            price_estimator,
            session_provider,
            Some(Arc::new(connect_override)),
        )
    }

    fn build(
        trade_client: Arc<TradeClient>,
        price_estimator: Arc<PriceEstimator>,
        session_provider: SessionProvider,
        connect_override: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self {
            shared: Arc::new(ManagerShared {
                inner: Mutex::new(ManagerState::new()),
                trade_client,
                price_estimator,
                session_provider,
                connect_override,
            }),
        }
    }

    // MARK: - Observable state

    pub fn status(&self) -> LiveSearchStatus {
        self.shared.lock().status.clone()
    }

    pub fn search_id(&self) -> Option<String> {
        self.shared.lock().search_id.clone()
    }

    pub fn league(&self) -> Option<String> {
        self.shared.lock().league.clone()
    }

    pub fn new_results(&self) -> Vec<PricedResult> {
        self.shared.lock().new_results.clone()
    }

    // MARK: - Lifecycle

    /// Start watching a search. A failed start is remembered so the UI can show why.
    pub fn start(&self, search_id: &str, league: &str) {
        self.clear();
        {
            let mut state = self.shared.lock();
            state.search_id = Some(search_id.to_string());
            state.league = Some(league.to_string());
        }
        if search_id.is_empty() {
            self.set_status(LiveSearchStatus::Failed(INVALID_SEARCH_MESSAGE.to_string()));
            return;
        }
        // Read the secret once per start; reconnects and token fetches reuse the cached copy.
        let session_result = (self.shared.session_provider)();
        let session = match session_result {
            Ok(Some(value)) if !value.is_empty() => {
                if validate_poesessid(&value).is_err() {
                    self.set_status(LiveSearchStatus::Failed(
                        INVALID_SESSION_MESSAGE.to_string(),
                    ));
                    return;
                }
                value
            }
            Ok(_) => {
                self.set_status(LiveSearchStatus::Failed(
                    MISSING_SESSION_MESSAGE.to_string(),
                ));
                return;
            }
            Err(error) => {
                // A read failure is an error, not proof that no POESESSID is saved.
                log(&format!("Live search session read failed: {error}"));
                self.set_status(LiveSearchStatus::Failed(format!(
                    "Couldn't read POESESSID: {error}"
                )));
                return;
            }
        };
        {
            let mut state = self.shared.lock();
            state.session = Some(session);
            state.reconnect_attempts = 0;
        }
        self.connect();
    }

    /// Stop the socket but keep the live results already found for this search.
    pub fn stop(&self) {
        let mut state = self.shared.lock();
        state.generation += 1;
        if let Some(task) = state.socket_task.take() {
            task.abort();
        }
        state.live_since = None;
        state.status = LiveSearchStatus::Idle;
    }

    /// Stop and forget the search, its live results and the cached session.
    pub fn clear(&self) {
        self.stop();
        let mut state = self.shared.lock();
        state.search_id = None;
        state.league = None;
        state.new_results.clear();
        state.reconnect_attempts = 0;
        // Dropping the Zeroizing<String> wipes the cached secret.
        state.session = None;
    }

    // MARK: - Requests & pinning

    pub fn is_auth_failure(error: &TradeError) -> bool {
        matches!(error, TradeError::HttpError(401 | 403, _))
    }

    /// True only for `wss://pathofexile2.com/api/trade/live/poe2/...` with no subdomain,
    /// userinfo, custom port, query or fragment. Checked before the Cookie header is attached.
    pub fn is_pinned_live_url(url: &str) -> bool {
        if !url.starts_with(LIVE_WS_ORIGIN) || url.contains('@') || url.contains('?') || url.contains('#') {
            return false;
        }
        let Ok(parsed) = reqwest::Url::parse(url) else {
            return false;
        };
        parsed.scheme() == "wss"
            && parsed.host_str() == Some(LIVE_WS_HOST)
            && parsed.port().is_none()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && parsed.path().starts_with(LIVE_WS_PATH_PREFIX)
    }

    /// Build the pinned live-socket URL and trade headers. The URL always comes from
    /// `TradeClient::live_websocket_url`; callers cannot supply an arbitrary host.
    pub(crate) fn live_request(search_id: &str, league: &str, session: &str) -> LiveRequest {
        let url = TradeClient::live_websocket_url(league, search_id);
        let pinned = Self::is_pinned_live_url(&url);
        debug_assert!(pinned, "live search URL must be pinned to pathofexile2.com");
        // Fails closed: without a pinned URL and a valid session no headers (and no Cookie) are built.
        let headers = if pinned && validate_poesessid(session).is_ok() {
            vec![
                ("Cookie", Zeroizing::new(format!("POESESSID={session}"))),
                (
                    "Origin",
                    Zeroizing::new("https://pathofexile2.com".to_string()),
                ),
                (
                    "Referer",
                    Zeroizing::new(format!(
                        "https://pathofexile2.com/trade/search/poe2/{}/{}/live",
                        TradeClient::encode_path_component(league),
                        TradeClient::encode_path_component(search_id)
                    )),
                ),
                (
                    "User-Agent",
                    Zeroizing::new(TradeClient::BROWSER_USER_AGENT.to_string()),
                ),
                ("Accept", Zeroizing::new("*/*".to_string())),
                (
                    "Accept-Language",
                    Zeroizing::new("en-US,en;q=0.9".to_string()),
                ),
                (
                    "X-Requested-With",
                    Zeroizing::new("XMLHttpRequest".to_string()),
                ),
            ]
        } else {
            Vec::new()
        };
        LiveRequest { url, headers }
    }

    /// Dedupe against existing ids and keep only the newest `limit` results.
    pub fn capped_results(
        existing: &[PricedResult],
        adding: &[PricedResult],
        limit: usize,
    ) -> Vec<PricedResult> {
        let known: HashSet<&str> = existing
            .iter()
            .map(|result| result.listing.id.as_str())
            .collect();
        let unique: Vec<PricedResult> = adding
            .iter()
            .filter(|result| !known.contains(result.listing.id.as_str()))
            .cloned()
            .collect();
        let mut combined = existing.to_vec();
        combined.extend(unique);
        if combined.len() > limit {
            combined.split_off(combined.len() - limit)
        } else {
            combined
        }
    }

    // MARK: - Socket

    fn set_status(&self, status: LiveSearchStatus) {
        self.shared.lock().status = status;
    }

    fn is_current(&self, generation: u64) -> bool {
        self.shared.lock().generation == generation
    }

    fn connect(&self) {
        let (search_id, league, session, generation) = {
            let state = self.shared.lock();
            (
                state.search_id.clone(),
                state.league.clone(),
                state.session.clone(),
                state.generation,
            )
        };
        let (Some(search_id), Some(league)) = (search_id, league) else {
            return;
        };
        let Some(session) = session else {
            self.set_status(LiveSearchStatus::Failed(
                MISSING_SESSION_MESSAGE.to_string(),
            ));
            return;
        };
        let url = TradeClient::live_websocket_url(&league, &search_id);
        if !Self::is_pinned_live_url(&url) {
            self.set_status(LiveSearchStatus::Failed(INVALID_URL_MESSAGE.to_string()));
            return;
        }
        {
            let mut state = self.shared.lock();
            if state.generation != generation {
                return;
            }
            state.status = LiveSearchStatus::Connecting;
        }
        if let Some(connect_override) = &self.shared.connect_override {
            connect_override();
            return;
        }
        let request = Self::live_request(&search_id, &league, &session);
        log(&format!("Live search connecting: {url} league={league}"));
        let task = runtime().spawn(Self::run_socket(Arc::clone(&self.shared), request, generation));
        let mut state = self.shared.lock();
        if state.generation == generation {
            state.socket_task = Some(task.abort_handle());
        } else {
            task.abort();
        }
    }

    async fn run_socket(shared: Arc<ManagerShared>, request: LiveRequest, generation: u64) {
        let this = LiveSearchManager { shared };
        if !this.is_current(generation) {
            return;
        }
        if !Self::is_pinned_live_url(&request.url) {
            this.set_status(LiveSearchStatus::Failed(INVALID_URL_MESSAGE.to_string()));
            return;
        }
        let Ok(uri) = request.url.parse::<Uri>() else {
            this.set_status(LiveSearchStatus::Failed(INVALID_URL_MESSAGE.to_string()));
            return;
        };
        let mut builder = ClientRequestBuilder::new(uri);
        // Consume headers so each Zeroizing<String> wipes its copy as soon as it is handed off.
        for (name, value) in request.headers {
            builder = builder.with_header(name, value.as_str().to_string());
        }
        let connected =
            tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(builder)).await;
        let ws = match connected {
            Ok(Ok((ws, _response))) => ws,
            Ok(Err(error)) => {
                let disconnect = match &error {
                    WsError::Http(response) => {
                        Disconnect::HandshakeFailed(format!("status={}", response.status()))
                    }
                    other => Disconnect::Other(other.to_string()),
                };
                this.handle_disconnect(disconnect, generation);
                return;
            }
            Err(_) => {
                this.handle_disconnect(
                    Disconnect::Other("handshake timed out".to_string()),
                    generation,
                );
                return;
            }
        };
        let (mut sink, mut stream) = ws.split();
        let mut ping = tokio::time::interval(PING_INTERVAL);
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ping.tick().await; // consume the immediate first tick
        loop {
            tokio::select! {
                message = stream.next() => {
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            if this.is_current(generation) {
                                let event = LiveSearchProtocol::parse(text.as_bytes());
                                if this.handle_event(event, generation) {
                                    // Server reported an error: match Swift's ping cancel + close.
                                    break;
                                }
                            }
                        }
                        Some(Ok(Message::Binary(data))) => {
                            if this.is_current(generation) {
                                let event = LiveSearchProtocol::parse(&data);
                                if this.handle_event(event, generation) {
                                    break;
                                }
                            }
                        }
                        Some(Ok(Message::Close(frame))) => {
                            let (code, reason) = match frame {
                                Some(frame) => (Some(u16::from(frame.code)), frame.reason.to_string()),
                                None => (None, String::new()),
                            };
                            this.handle_disconnect(Disconnect::Closed { code, reason }, generation);
                            return;
                        }
                        None => {
                            this.handle_disconnect(Disconnect::Other("connection closed".into()), generation);
                            return;
                        }
                        Some(Err(error)) => {
                            this.handle_disconnect(Disconnect::Other(error.to_string()), generation);
                            return;
                        }
                        Some(Ok(Message::Ping(_)))
                        | Some(Ok(Message::Pong(_)))
                        | Some(Ok(Message::Frame(_))) => {}
                    }
                }
                _ = ping.tick() => {
                    let live = {
                        let state = this.shared.lock();
                        state.generation == generation && state.status == LiveSearchStatus::Live
                    };
                    if live && sink.send(Message::Ping(Default::default())).await.is_err() {
                        this.handle_disconnect(Disconnect::Other("ping failed".into()), generation);
                        return;
                    }
                }
            }
        }
        let _ = sink.close().await;
    }

    /// Returns true when the socket should be closed (server error frame).
    fn handle_event(&self, event: LiveSearchEvent, generation: u64) -> bool {
        match event {
            LiveSearchEvent::Authenticated => {
                self.mark_live(generation);
                let search = self.search_id().unwrap_or_else(|| "?".to_string());
                log(&format!("Live search connected: search={search}"));
                false
            }
            LiveSearchEvent::NewListings(ids) => {
                self.mark_live(generation);
                self.fetch_new_listings(ids, generation);
                false
            }
            LiveSearchEvent::Error(message) => {
                {
                    let mut state = self.shared.lock();
                    if state.generation != generation {
                        return true;
                    }
                    // This task is the socket; it breaks out of the loop and closes below.
                    state.socket_task = None;
                    state.live_since = None;
                    state.status = LiveSearchStatus::Failed(message.clone());
                }
                log(&format!("Live search error: {message}"));
                true
            }
            LiveSearchEvent::Ignored => false,
        }
    }

    fn mark_live(&self, generation: u64) {
        let mut state = self.shared.lock();
        if state.generation != generation {
            return;
        }
        state.status = LiveSearchStatus::Live;
        // Auth arrives even when the server closes right after; only uptime resets retries.
        if state.live_since.is_none() {
            state.live_since = Some(Instant::now());
        }
    }

    fn fetch_new_listings(&self, ids: Vec<String>, generation: u64) {
        let (search_id, league) = {
            let state = self.shared.lock();
            (state.search_id.clone(), state.league.clone())
        };
        let (Some(search_id), Some(league)) = (search_id, league) else {
            return;
        };
        if ids.is_empty() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        // Tokens expire in ~10s, so fetch right away; blocking HTTP/pricing stays off the runtime threads.
        runtime().spawn_blocking(move || {
            let manager = LiveSearchManager { shared };
            if !manager.is_current(generation) {
                return;
            }
            let Some(session) = manager.shared.lock().session.clone() else {
                return;
            };
            let mut fetched = Vec::new();
            for batch in ids.chunks(FETCH_BATCH_SIZE) {
                match manager
                    .shared
                    .trade_client
                    .fetch(batch, &search_id, Some(session.as_str()))
                {
                    Ok(listings) => fetched.extend(listings),
                    Err(error) => {
                        log(&format!("Live search fetch failed: {error}"));
                        if Self::is_auth_failure(&error) {
                            manager.handle_fetch_auth_failure(generation);
                            return;
                        }
                    }
                }
            }
            if fetched.is_empty() || !manager.is_current(generation) {
                return;
            }
            let priced = manager
                .shared
                .price_estimator
                .price_live_listings(&fetched, &league);
            if priced.is_empty() || !manager.is_current(generation) {
                return;
            }
            let mut state = manager.shared.lock();
            if state.generation != generation {
                return;
            }
            let existing = std::mem::take(&mut state.new_results);
            let known: HashSet<&str> = existing
                .iter()
                .map(|result| result.listing.id.as_str())
                .collect();
            let fresh: Vec<PricedResult> = priced
                .into_iter()
                .filter(|result| !known.contains(result.listing.id.as_str()))
                .collect();
            let count = fresh.len();
            state.new_results = Self::capped_results(&existing, &fresh, CAPPED_RESULTS_LIMIT);
            log(&format!("Live search: {count} new listing(s)"));
        });
    }

    fn handle_fetch_auth_failure(&self, generation: u64) {
        let mut state = self.shared.lock();
        if state.generation != generation {
            return;
        }
        state.generation += 1;
        if let Some(task) = state.socket_task.take() {
            task.abort();
        }
        state.live_since = None;
        state.status = LiveSearchStatus::Failed(AUTH_FAILED_MESSAGE.to_string());
    }

    fn handle_disconnect(&self, disconnect: Disconnect, generation: u64) {
        let reconnect_delay = {
            let mut state = self.shared.lock();
            if state.generation != generation {
                return;
            }
            state.socket_task = None;
            match disconnect {
                Disconnect::HandshakeFailed(detail) => {
                    state.live_since = None;
                    // Swift's -1011 badServerResponse: don't retry a rejected handshake.
                    state.status = LiveSearchStatus::Failed(HANDSHAKE_FAILED_MESSAGE.to_string());
                    log(&format!("Live search handshake failed: {detail}"));
                    return;
                }
                Disconnect::Closed { code, reason } => {
                    let detail = format!(
                        "code={} reason={reason}",
                        code.map_or_else(|| "none".to_string(), |code| code.to_string())
                    );
                    let fatal = match code {
                        Some(CLOSE_RATE_LIMITED) | Some(CLOSE_RATE_LIMITED_ALT) => {
                            Some(RATE_LIMITED_MESSAGE)
                        }
                        Some(CLOSE_AUTH_FAILED) => Some(AUTH_FAILED_MESSAGE),
                        Some(CLOSE_EXPIRED) | Some(CLOSE_POLICY_EXPIRED) => Some(EXPIRED_MESSAGE),
                        _ => None,
                    };
                    if let Some(message) = fatal {
                        state.live_since = None;
                        state.status = LiveSearchStatus::Failed(message.to_string());
                        log(&format!("Live search closed: {detail}"));
                        return;
                    }
                    match Self::schedule_retry(
                        &mut state,
                        detail,
                        code == Some(CLOSE_SERVER_RESTART),
                    ) {
                        Some(delay) => delay,
                        None => return,
                    }
                }
                Disconnect::Other(detail) => {
                    match Self::schedule_retry(&mut state, detail, false) {
                        Some(delay) => delay,
                        None => return,
                    }
                }
            }
        };
        let shared = Arc::clone(&self.shared);
        runtime().spawn(async move {
            tokio::time::sleep(Duration::from_secs(reconnect_delay)).await;
            let should_reconnect = {
                let state = shared.lock();
                state.generation == generation && state.status == LiveSearchStatus::Connecting
            };
            if should_reconnect {
                LiveSearchManager { shared }.connect();
            }
        });
    }

    /// Returns the retry delay, or `None` when the retry was not scheduled (already failed
    /// or attempts exhausted).
    fn schedule_retry(state: &mut ManagerState, detail: String, server_restart: bool) -> Option<u64> {
        if matches!(state.status, LiveSearchStatus::Failed(_)) {
            return None;
        }
        // Auth-then-close must not reset the backoff, or an immediate close loops forever.
        if state
            .live_since
            .take()
            .is_some_and(|since| since.elapsed() >= STABLE_CONNECTION)
        {
            state.reconnect_attempts = 0;
        }
        if state.reconnect_attempts >= MAX_RECONNECT_ATTEMPTS {
            state.status = LiveSearchStatus::Failed(DISCONNECTED_MESSAGE.to_string());
            log(&format!("Live search disconnected; giving up ({detail})"));
            return None;
        }
        state.reconnect_attempts += 1;
        state.status = LiveSearchStatus::Connecting;
        let delay = if cfg!(test) {
            0
        } else if server_restart {
            30
        } else {
            2u64.saturating_pow(state.reconnect_attempts).min(30)
        };
        log(&format!(
            "Live search disconnected; retrying in {delay}s ({detail})"
        ));
        Some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::cache::CacheStore;
    use crate::price_estimator::PricedResult;
    use crate::scout::Poe2ScoutClient;
    use crate::trade::{FetchedItem, FetchedListing, ListingInfo, ListingPrice};
    use poe2holder_core::ModMatcher;
    use uuid::Uuid;

    fn test_trade_and_estimator() -> (Arc<TradeClient>, Arc<PriceEstimator>) {
        let dir = std::env::temp_dir().join(format!(
            "poe2holder-live-search-test-{}",
            Uuid::new_v4()
        ));
        let trade = Arc::new(TradeClient::new(CacheStore::at(dir.join("trade"))));
        let scout = Arc::new(Poe2ScoutClient::new(CacheStore::at(dir.join("scout"))));
        let estimator = Arc::new(PriceEstimator::new(
            Arc::clone(&trade),
            scout,
            Arc::new(ModMatcher::new()),
        ));
        (trade, estimator)
    }

    fn listing(id: &str, amount: f64, currency: &str) -> FetchedListing {
        FetchedListing {
            id: id.to_string(),
            item: FetchedItem::default(),
            listing: ListingInfo {
                price: Some(ListingPrice {
                    r#type: None,
                    amount: Some(amount),
                    currency: Some(currency.to_string()),
                }),
                whisper: None,
                ..Default::default()
            },
        }
    }

    fn priced(listing: FetchedListing) -> PricedResult {
        let whisper = listing.listing.whisper.clone();
        PricedResult {
            id: Uuid::new_v4(),
            listing,
            chaos_value: None,
            whisper,
        }
    }

    fn make_manager(
        reads: Arc<AtomicUsize>,
        connects: Arc<AtomicUsize>,
        session: impl Fn() -> Result<Option<Zeroizing<String>>, SecretError> + Send + Sync + 'static,
    ) -> LiveSearchManager {
        let (trade, estimator) = test_trade_and_estimator();
        let provider: SessionProvider = Arc::new(move || {
            reads.fetch_add(1, Ordering::SeqCst);
            session()
        });
        LiveSearchManager::with_connect_override(trade, estimator, provider, move || {
            connects.fetch_add(1, Ordering::SeqCst);
        })
    }

    // MARK: - Requests / protocol

    #[test]
    fn live_request_builds_pinned_url_and_trade_headers() {
        let request = LiveSearchManager::live_request(
            "H4sI+abc/def=",
            "Conquerors of Wraeclast",
            "abc123",
        );
        assert_eq!(
            request.url,
            "wss://pathofexile2.com/api/trade/live/poe2/Conquerors%20of%20Wraeclast/H4sI%2Babc%2Fdef%3D"
        );
        assert_eq!(request.header("Cookie").as_deref(), Some("POESESSID=abc123"));
        assert_eq!(request.header("Origin").as_deref(), Some("https://pathofexile2.com"));
        assert_eq!(
            request.header("Referer").as_deref(),
            Some("https://pathofexile2.com/trade/search/poe2/Conquerors%20of%20Wraeclast/H4sI%2Babc%2Fdef%3D/live")
        );
        assert_eq!(
            request.header("User-Agent").as_deref(),
            Some(TradeClient::BROWSER_USER_AGENT)
        );
        assert_eq!(request.header("Accept").as_deref(), Some("*/*"));
        assert_eq!(request.header("Accept-Language").as_deref(), Some("en-US,en;q=0.9"));
        assert_eq!(request.header("X-Requested-With").as_deref(), Some("XMLHttpRequest"));
        assert_eq!(request.headers.len(), 7);
    }

    #[test]
    fn live_request_fails_closed_for_invalid_session() {
        let request = LiveSearchManager::live_request("search-1", "Standard", "abc;def");
        assert!(request.headers.is_empty());
        assert_eq!(request.header("Cookie"), None);
    }

    #[test]
    fn pinned_url_rejects_other_hosts_userinfo_ports_and_schemes() {
        assert!(LiveSearchManager::is_pinned_live_url(
            "wss://pathofexile2.com/api/trade/live/poe2/Standard/search-1"
        ));
        for url in [
            "wss://evil.pathofexile2.com/api/trade/live/poe2/Standard/search-1",
            "wss://pathofexile2.com.evil.example/api/trade/live/poe2/Standard/search-1",
            "wss://evil.example/api/trade/live/poe2/Standard/search-1",
            "wss://user@pathofexile2.com/api/trade/live/poe2/Standard/search-1",
            "wss://user:pass@pathofexile2.com/api/trade/live/poe2/Standard/search-1",
            "wss://pathofexile2.com:8443/api/trade/live/poe2/Standard/search-1",
            "wss://pathofexile2.com:443/api/trade/live/poe2/Standard/search-1",
            "ws://pathofexile2.com/api/trade/live/poe2/Standard/search-1",
            "https://pathofexile2.com/api/trade/live/poe2/Standard/search-1",
            "wss://pathofexile2.com/api/trade/fetch/abc?query=x",
            "wss://pathofexile2.com/api/trade/live/poe2/Standard/search-1?x=1",
            "wss://pathofexile2.com/api/trade/live/poe2/Standard/search-1#frag",
            "not a url",
        ] {
            assert!(
                !LiveSearchManager::is_pinned_live_url(url),
                "expected rejected: {url}"
            );
        }
    }

    #[test]
    fn is_auth_failure_matches_only_401_and_403() {
        assert!(LiveSearchManager::is_auth_failure(&TradeError::HttpError(
            401,
            String::new()
        )));
        assert!(LiveSearchManager::is_auth_failure(&TradeError::HttpError(
            403,
            String::new()
        )));
        assert!(!LiveSearchManager::is_auth_failure(&TradeError::HttpError(
            500,
            String::new()
        )));
        assert!(!LiveSearchManager::is_auth_failure(&TradeError::HttpError(
            429,
            String::new()
        )));
        assert!(!LiveSearchManager::is_auth_failure(&TradeError::NetworkError(
            "offline".into()
        )));
        assert!(!LiveSearchManager::is_auth_failure(&TradeError::ParseError(
            "bad".into()
        )));
    }

    #[test]
    fn protocol_parses_auth_new_and_error() {
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"auth": true}"#),
            LiveSearchEvent::Authenticated
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"new": ["a", "b"], "result": []}"#),
            LiveSearchEvent::NewListings(vec!["a".into(), "b".into()])
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"error": {"message": "Invalid query"}}"#),
            LiveSearchEvent::Error("Invalid query".into())
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"new": []}"#),
            LiveSearchEvent::Ignored
        );
        assert_eq!(
            LiveSearchProtocol::parse(b"not json"),
            LiveSearchEvent::Ignored
        );
        // Non-string members reject the whole legacy `new` array like Swift's `as? [String]`.
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"new": ["a", 5]}"#),
            LiveSearchEvent::Ignored
        );
    }

    #[test]
    fn protocol_parses_result_token_and_ignores_result_array() {
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"result": "a.b.c", "count": 2}"#),
            LiveSearchEvent::NewListings(vec!["a.b.c".into()])
        );
        assert_eq!(
            LiveSearchProtocol::parse(
                br#"{"result": "eyJhbGciOiJIUzI1NiJ9.abc-def_ghi.jkl", "count": 1}"#
            ),
            LiveSearchEvent::NewListings(vec!["eyJhbGciOiJIUzI1NiJ9.abc-def_ghi.jkl".into()])
        );
        // Result token wins over a legacy new array in the same frame.
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"result": "tok.1", "new": ["a"]}"#),
            LiveSearchEvent::NewListings(vec!["tok.1".into()])
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"result": ["a", "b"]}"#),
            LiveSearchEvent::Ignored
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"result": "", "new": ["a"]}"#),
            LiveSearchEvent::NewListings(vec!["a".into()])
        );
        assert_eq!(
            LiveSearchProtocol::parse(br#"{"result": ""}"#),
            LiveSearchEvent::Ignored
        );
    }

    #[test]
    fn capped_results_dedupes_and_keeps_newest_entries() {
        let existing: Vec<PricedResult> = (0..100)
            .map(|index| priced(listing(&format!("old{index}"), 1.0, "divine")))
            .collect();
        let adding = vec![
            priced(listing("old0", 1.0, "divine")),
            priced(listing("new1", 1.0, "divine")),
            priced(listing("new2", 1.0, "divine")),
        ];

        let capped = LiveSearchManager::capped_results(&existing, &adding, CAPPED_RESULTS_LIMIT);

        assert_eq!(capped.len(), 100);
        assert_eq!(capped.first().unwrap().listing.id, "old2");
        let ids: Vec<&str> = capped[capped.len() - 2..]
            .iter()
            .map(|result| result.listing.id.as_str())
            .collect();
        assert_eq!(ids, vec!["new1", "new2"]);
        let unique: HashSet<&str> = capped
            .iter()
            .map(|result| result.listing.id.as_str())
            .collect();
        assert_eq!(unique.len(), 100);
    }

    // MARK: - Session lifecycle

    #[test]
    fn start_reads_session_once_and_connects() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });

        manager.start("search-1", "Standard");

        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);
    }

    #[test]
    fn start_with_missing_session_fails() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || Ok(None));

        manager.start("search-1", "Standard");

        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(MISSING_SESSION_MESSAGE.to_string())
        );
    }

    #[test]
    fn start_with_empty_session_fails() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new(String::new())))
        });

        manager.start("search-1", "Standard");

        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(MISSING_SESSION_MESSAGE.to_string())
        );
    }

    #[test]
    fn start_with_invalid_session_fails_without_connecting() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc;def".to_string())))
        });

        manager.start("search-1", "Standard");

        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(INVALID_SESSION_MESSAGE.to_string())
        );
    }

    #[test]
    fn invalid_search_id_fails_before_reading_session() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });

        manager.start("", "Standard");

        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert_eq!(connects.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(INVALID_SEARCH_MESSAGE.to_string())
        );
    }

    #[test]
    fn clear_forgets_cached_session_and_restart_reads_provider_again() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });

        manager.start("search-1", "Standard");
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 1);

        manager.clear();
        assert_eq!(manager.status(), LiveSearchStatus::Idle);
        assert_eq!(manager.search_id(), None);
        assert_eq!(manager.league(), None);

        manager.start("search-2", "Standard");
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(connects.load(Ordering::SeqCst), 2);
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);
    }

    #[test]
    fn session_provider_error_surfaces_without_connecting_or_caching() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), move || {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(SecretError::Platform("keychain locked".into()))
            } else {
                Ok(Some(Zeroizing::new("abc".to_string())))
            }
        });

        manager.start("search-1", "Standard");
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(connects.load(Ordering::SeqCst), 0);
        match manager.status() {
            LiveSearchStatus::Failed(message) => {
                assert!(message.contains("Couldn't read POESESSID"));
                assert!(message.contains("keychain locked"));
            }
            other => panic!("expected failed status, got {other:?}"),
        }

        // Nothing was cached from the failed read: a later start reads again and connects.
        manager.start("search-1", "Standard");
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);
    }

    // MARK: - Reconnect / auth-failure state machine

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for background reconnect"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn disconnect_increments_attempts_and_reconnects() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });
        manager.start("search-1", "Standard");
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        let generation = manager.shared.lock().generation;

        manager.handle_disconnect(Disconnect::Other("closed".into()), generation);
        assert_eq!(manager.shared.lock().reconnect_attempts, 1);
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);
        wait_until(|| connects.load(Ordering::SeqCst) == 2);
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);

        manager.handle_event(LiveSearchEvent::Authenticated, generation);
        assert_eq!(manager.status(), LiveSearchStatus::Live);
        // Auth arrives even when the server closes right away; it must not reset retries.
        assert_eq!(manager.shared.lock().reconnect_attempts, 1);

        // A connection that stayed live long enough resets the retry counter on disconnect.
        manager.shared.lock().live_since = Some(Instant::now() - STABLE_CONNECTION);
        manager.handle_disconnect(Disconnect::Other("closed".into()), generation);
        assert_eq!(manager.shared.lock().reconnect_attempts, 1);
    }

    #[test]
    fn non_retryable_close_codes_fail_without_reconnecting() {
        for (code, expected) in [
            (CLOSE_RATE_LIMITED, RATE_LIMITED_MESSAGE),
            (CLOSE_RATE_LIMITED_ALT, RATE_LIMITED_MESSAGE),
            (CLOSE_AUTH_FAILED, AUTH_FAILED_MESSAGE),
            (CLOSE_EXPIRED, EXPIRED_MESSAGE),
            (CLOSE_POLICY_EXPIRED, EXPIRED_MESSAGE),
        ] {
            let reads = Arc::new(AtomicUsize::new(0));
            let connects = Arc::new(AtomicUsize::new(0));
            let manager = make_manager(reads, connects.clone(), || {
                Ok(Some(Zeroizing::new("abc".to_string())))
            });
            manager.start("search-1", "Standard");
            let generation = manager.shared.lock().generation;

            manager.handle_disconnect(
                Disconnect::Closed {
                    code: Some(code),
                    reason: String::new(),
                },
                generation,
            );
            assert_eq!(
                manager.status(),
                LiveSearchStatus::Failed(expected.to_string()),
                "close code {code}"
            );
            assert_eq!(connects.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn server_restart_close_code_retries() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads, connects, || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });
        manager.start("search-1", "Standard");
        let generation = manager.shared.lock().generation;

        manager.handle_disconnect(
            Disconnect::Closed {
                code: Some(CLOSE_SERVER_RESTART),
                reason: "restart".into(),
            },
            generation,
        );
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);
        assert_eq!(manager.shared.lock().reconnect_attempts, 1);
    }

    #[test]
    fn reconnect_gives_up_after_max_attempts() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });
        manager.start("search-1", "Standard");
        let generation = manager.shared.lock().generation;

        for _ in 0..MAX_RECONNECT_ATTEMPTS {
            manager.handle_disconnect(Disconnect::Other("closed".into()), generation);
        }
        assert_eq!(
            manager.shared.lock().reconnect_attempts,
            MAX_RECONNECT_ATTEMPTS
        );
        assert_eq!(manager.status(), LiveSearchStatus::Connecting);

        manager.handle_disconnect(Disconnect::Other("closed".into()), generation);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(DISCONNECTED_MESSAGE.to_string())
        );
        assert_eq!(
            manager.shared.lock().reconnect_attempts,
            MAX_RECONNECT_ATTEMPTS
        );
    }

    #[test]
    fn handshake_failure_does_not_retry() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });
        manager.start("search-1", "Standard");
        let generation = manager.shared.lock().generation;
        let connects_before = connects.load(Ordering::SeqCst);

        manager.handle_disconnect(Disconnect::HandshakeFailed("status=403".into()), generation);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(HANDSHAKE_FAILED_MESSAGE.to_string())
        );
        assert_eq!(manager.shared.lock().reconnect_attempts, 0);
        assert_eq!(connects.load(Ordering::SeqCst), connects_before);

        // A late transport disconnect for the same generation is ignored once Failed.
        manager.handle_disconnect(Disconnect::Other("closed".into()), generation);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(HANDSHAKE_FAILED_MESSAGE.to_string())
        );
        assert_eq!(manager.shared.lock().reconnect_attempts, 0);
        assert_eq!(connects.load(Ordering::SeqCst), connects_before);
    }

    #[test]
    fn fetch_auth_failure_bumps_generation_and_fails() {
        let reads = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(AtomicUsize::new(0));
        let manager = make_manager(reads.clone(), connects.clone(), || {
            Ok(Some(Zeroizing::new("abc".to_string())))
        });
        manager.start("search-1", "Standard");
        let generation = manager.shared.lock().generation;

        manager.handle_fetch_auth_failure(generation);
        assert_eq!(manager.shared.lock().generation, generation + 1);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(AUTH_FAILED_MESSAGE.to_string())
        );

        // Stale-generation events and repeated auth failures are ignored.
        manager.handle_event(LiveSearchEvent::Authenticated, generation);
        manager.handle_fetch_auth_failure(generation);
        assert_eq!(manager.shared.lock().generation, generation + 1);
        assert_eq!(
            manager.status(),
            LiveSearchStatus::Failed(AUTH_FAILED_MESSAGE.to_string())
        );
    }
}

//! Network capture and interception for a browser session (D-14): an embedded HTTP(S) proxy the session's
//! data store sends all its traffic through.
//!
//! - HTTPS is decrypted with the session's own CA (trusted only by that session's pages) while decryption is on,
//!   and otherwise tunnelled as-is (recorded as one `CONNECT` exchange with its sizes).
//! - Plain HTTP arrives either inside `CONNECT` tunnels (WebKit on macOS) or in absolute form (libsoup on Linux).
//! - The real servers' certificates are checked here, with the platform verifier.
//! - Interception rules hold, change, drop or answer requests; captured requests can be replayed.
//!
//! Platform independent: the macOS and Linux hosts both embed it. It runs on its own tokio runtime; the API is
//! synchronous (callable from the hosts' own threads, never from inside a [`Hooks`] callback).

mod ca;
mod encoding;
mod io;
pub mod learn;
mod secrets;
mod server;
mod store;
mod upstream;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use pw_protocol::net::{
    Decision, Exchange, ExchangeState, ExchangeSummary, Modification, Rule, RuleInfo,
};

pub use secrets::{carries_placeholder, credential_header, has_placeholder, mask_tokens};
pub use store::{Attribution, View};

/// The request a [`Hooks::attribute`] call is about.
pub struct RequestMeta<'a> {
    pub method: &'a str,
    /// Full URL (`https://host/path?query`; for a tunnel that isn't decrypted, `https://host/`).
    pub url: &'a str,
    pub headers: &'a http::HeaderMap,
}

/// Something that happened to an exchange: `net.request`, `net.response`, `net.held`, `net.ws`.
#[derive(Debug, Clone)]
pub struct NetEvent {
    pub kind: &'static str,
    pub summary: ExchangeSummary,
    /// The agent the exchange belongs to, when attributed to its page.
    pub owner: Option<String>,
}

/// How the proxy reaches its host: called on the proxy's threads, so keep them short and non-blocking.
pub trait Hooks: Send + Sync + 'static {
    /// Which page (and agent, action) a request belongs to, as far as the host can tell.
    fn attribute(&self, request: &RequestMeta<'_>) -> Attribution;
    fn event(&self, event: NetEvent);
    /// Sends a request of the session's own (`Proxy::send`, a replay) with the platform's HTTP client, where the
    /// host has one that a server takes for the browser's (the same TLS hello and HTTP/2 preface as the engine's
    /// pages). `None`: the host has none, and this crate's client sends it. Called off the async runtime; may block.
    fn send(&self, _request: &Outgoing) -> Option<Result<Incoming, String>> {
        None
    }
}

/// A request of the session's own, whole (`Hooks::send`).
pub struct Outgoing {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: bytes::Bytes,
}

/// Its response, whole, the body as the server meant it (any content coding undone).
pub struct Incoming {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: bytes::Bytes,
}

pub struct Config {
    /// Where the session CA lives (created on first start).
    pub ca_dir: PathBuf,
    pub decrypt: bool,
    /// Keep response bodies.
    pub bodies: bool,
    /// Bytes kept per body.
    pub body_limit: usize,
    /// Exchanges kept in memory.
    pub keep: usize,
    /// Bytes of bodies kept in memory, all exchanges together.
    pub body_budget: usize,
    pub hold_timeout: Duration,
    /// `host:port` → address, bypassing DNS (tests: made-up hosts only the proxy resolves).
    pub host_overrides: HashMap<String, SocketAddr>,
    /// Extra trusted upstream roots, DER (tests: the fixture server's CA).
    pub extra_roots: Vec<Vec<u8>>,
}

impl Config {
    pub fn new(ca_dir: impl Into<PathBuf>) -> Self {
        Self {
            ca_dir: ca_dir.into(),
            decrypt: false,
            bodies: false,
            body_limit: 1 << 20,
            keep: 5_000,
            body_budget: 64 << 20,
            hold_timeout: Duration::from_secs(60),
            host_overrides: HashMap::new(),
            extra_roots: vec![],
        }
    }
}

pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A running proxy. Dropping it stops it.
/// Why a tunnel to a site couldn't be set up (`Proxy::unreachable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreachable {
    /// The name didn't resolve: no such site, or no network to ask.
    Name,
    /// The site refused the connection.
    Refused,
    /// The site didn't answer in time.
    TimedOut,
    Other,
}

pub struct Proxy {
    shared: Arc<server::Shared>,
    runtime: tokio::runtime::Runtime,
    port: u16,
}

impl Proxy {
    /// Why the last tunnel to `host:port` couldn't be set up, if that was at or after `since`. The engine reports
    /// every such failure the same way ("the network connection was lost"): this is the reason behind it.
    pub fn unreachable(
        &self,
        host: &str,
        port: u16,
        since: std::time::Instant,
    ) -> Option<Unreachable> {
        self.shared
            .unreachable
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&format!("{}:{port}", host.to_ascii_lowercase()))
            .filter(|(at, _)| *at >= since)
            .map(|(_, why)| *why)
    }

    pub fn start(config: Config, hooks: Arc<dyn Hooks>) -> std::io::Result<Proxy> {
        let ca = ca::Ca::load_or_create(&config.ca_dir)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pw-net")
            .enable_all()
            .build()?;
        // Made-up hosts and test servers' roots are known to this crate's client only.
        let platform_client = config.host_overrides.is_empty() && config.extra_roots.is_empty();
        let overrides = Arc::new(config.host_overrides);
        let tls = upstream::tls_config(&config.extra_roots).map_err(std::io::Error::other)?;
        let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))?;
        let port = listener.local_addr()?.port();
        let shared = {
            let _guard = runtime.enter();
            Arc::new(server::Shared {
                store: store::Store::new(config.keep, config.body_budget),
                hooks,
                ca,
                client: upstream::client(upstream::Connector {
                    overrides: overrides.clone(),
                    tls: tls.clone(),
                }),
                platform_client,
                tls_h1: {
                    let mut c = (*tls).clone();
                    c.alpn_protocols = vec![b"http/1.1".to_vec()];
                    Arc::new(c)
                },
                tls,
                overrides,
                decrypt: tokio::sync::watch::Sender::new(config.decrypt),
                bodies: AtomicBool::new(config.bodies),
                body_limit: config.body_limit,
                replay_limit: config.body_limit,
                hold_timeout_ms: AtomicU64::new(config.hold_timeout.as_millis() as u64),
                excluded: Default::default(),
                refused: Default::default(),
                handshake_cuts: Default::default(),
                staged: Default::default(),
                unreachable: Default::default(),
                secrets: Default::default(),
            })
        };
        runtime.spawn(server::accept_loop(listener, shared.clone()));
        Ok(Proxy {
            shared,
            runtime,
            port,
        })
    }

    /// The proxy listens on `127.0.0.1:port`.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The session CA certificate (DER): the only anchor the session's pages accept for decrypted connections.
    pub fn ca_der(&self) -> Vec<u8> {
        self.shared.ca.der().to_vec()
    }

    /// Decided per new tunnel. Turning it off also closes open decrypted connections once their current request is
    /// done; the engine reconnects through plain tunnels.
    pub fn set_decrypt(&self, on: bool) {
        self.shared.decrypt.send_replace(on);
    }

    /// The certificate chain the proxy presents for `host` (leaf, then the session CA), DER. The Linux host tells
    /// its engine to trust exactly this for that host (`allow_tls_certificate_for_host`).
    pub fn leaf_chain(&self, host: &str) -> Result<Vec<Vec<u8>>, String> {
        self.shared.ca.chain(host)
    }

    pub fn decrypt(&self) -> bool {
        *self.shared.decrypt.borrow()
    }

    pub fn set_bodies(&self, on: bool) {
        self.shared.bodies.store(on, Ordering::Relaxed);
    }

    pub fn bodies(&self) -> bool {
        self.shared.bodies.load(Ordering::Relaxed)
    }

    pub fn body_limit(&self) -> usize {
        self.shared.body_limit
    }

    pub fn hold_timeout(&self) -> Duration {
        Duration::from_millis(self.shared.hold_timeout_ms.load(Ordering::Relaxed))
    }

    /// Host globs never decrypted (e.g. sites that ask for a client certificate).
    pub fn set_excluded(&self, hosts: Vec<String>) {
        *self.shared.excluded.write().unwrap() = hosts;
    }

    /// `text` with every secret value this session has seen (cookies, credential headers, tokens in addresses,
    /// `act.fill_secret` values) and every token-shaped value as a placeholder: what may be shown to a model.
    pub fn mask_text(&self, text: &str) -> String {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared.store.mask_text(text, &secrets)
    }

    /// Every string of `v` as `mask_text` masks text: what a structured answer, an event or a journal entry may
    /// show a model. Addresses keep their query (only `mask_url` rewrites one, where an address is shown as such).
    pub fn mask_json(&self, v: &mut serde_json::Value) {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared.store.mask_json(v, &secrets)
    }

    /// `url` as `mask_text` masks text, and its credential query values (`token`, `sig`, …) as their slot's
    /// placeholder.
    pub fn mask_url(&self, url: &str) -> String {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared.store.mask_url(url, &secrets)
    }

    /// Whether `text` holds a secret value this session has seen (or an `act.fill_secret` value): what agents
    /// would see masked.
    pub fn reveals_secret(&self, text: &str) -> bool {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared.store.masks(text, &secrets)
    }

    /// Records what the engine reported for a request the proxy only saw as a tunnel (D-40): it becomes an ordinary
    /// exchange (`rule` = `inspector`) that `net.list` / `net.get` show and mask like any other, and whose secrets
    /// the vault learns, so placeholders for them resolve in `net.send`. Bodies as the proxy keeps them: request
    /// bodies for replay, response bodies only with `bodies` on; both within the usual limits.
    pub fn record_engine(&self, e: EngineExchange, who: Attribution) -> u64 {
        // The body is decoded already: an encoding header would have it decoded twice.
        let response_headers: Vec<_> = e
            .response_headers
            .into_iter()
            .filter(|h| !h.name.eq_ignore_ascii_case("content-encoding"))
            .collect();
        let method = if e.method.is_empty() {
            "GET".to_string()
        } else {
            e.method
        };
        let id = self.shared.store.insert(|id| {
            let mut r =
                server::record(id, &method, e.url, e.resource, true, who, e.request_headers);
            r.status = e.status;
            r.response_headers = response_headers;
            r.state = ExchangeState::Done;
            r.rule = Some("inspector".into());
            r
        });
        if let Some(b) = e.request_body {
            let n = b.len();
            let keep = n.min(self.shared.replay_limit);
            self.shared.store.set_body(
                id,
                true,
                bytes::Bytes::from(b[..keep].to_vec()),
                n as u64,
                keep < n,
            );
        }
        if let Some(b) = e.response_body.filter(|_| self.bodies()) {
            let n = b.len();
            let keep = n.min(self.shared.body_limit);
            self.shared.store.set_body(
                id,
                false,
                bytes::Bytes::from(b[..keep].to_vec()),
                n as u64,
                keep < n,
            );
        }
        id
    }

    /// The answer's body of an exchange recorded from the engine before its body was in (`record_engine`): kept as
    /// `record_engine` keeps one.
    pub fn engine_body(&self, id: u64, body: Vec<u8>) {
        if !self.bodies() {
            return;
        }
        let n = body.len();
        let keep = n.min(self.shared.body_limit);
        self.shared.store.set_body(
            id,
            false,
            bytes::Bytes::from(body[..keep].to_vec()),
            n as u64,
            keep < n,
        );
    }

    /// Hosts whose pages refused the session's certificate, now tunnelled without decryption (their traffic is
    /// still recorded: host, timing, sizes).
    pub fn undecryptable(&self) -> Vec<String> {
        self.shared
            .refused
            .read()
            .unwrap()
            .iter()
            .cloned()
            .collect()
    }

    /// Answers the next request for exactly `url` with `response`, without contacting the server (the host uses it to
    /// hand the engine data through its normal network path, e.g. `Set-Cookie` headers). Until then, `url`'s host is
    /// decrypted even if decryption is off. `unstage` withdraws it.
    pub fn stage(&self, url: &str, response: pw_protocol::net::Mock) {
        self.shared
            .staged
            .lock()
            .unwrap()
            .insert(url.to_string(), response);
    }

    pub fn unstage(&self, url: &str) {
        self.shared.staged.lock().unwrap().remove(url);
    }

    /// Values shown as `⟦pw:secret⟧` in [`View::Agent`] output wherever they appear (`act.fill_secret`).
    pub fn add_secret(&self, value: &str) {
        let mut s = self.shared.secrets.write().unwrap();
        if !s.iter().any(|v| v == value) {
            s.push(value.to_string());
        }
    }

    /// Exchanges with `id > since`, oldest first, that `visible` admits.
    pub fn list(
        &self,
        since: u64,
        limit: usize,
        view: View,
        visible: impl Fn(&Attribution) -> bool,
        url: Option<&str>,
        state: Option<ExchangeState>,
    ) -> Vec<ExchangeSummary> {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared
            .store
            .list(since, limit, view, &secrets, visible, |r| {
                url.is_none_or(|u| store::has(u, &r.url)) && state.is_none_or(|s| r.state == s)
            })
    }

    /// `m` with its secret placeholders (D-39) replaced by their live values, for changing exchange `of`; or why
    /// it may not be: a placeholder resolves only in its own slot (a cookie, a header, a query parameter of the same
    /// name), to the host or origin it came from, and only for whom `visible` admits an exchange it was seen in.
    pub fn resolve_placeholders(
        &self,
        of: u64,
        m: &Modification,
        visible: impl Fn(&Attribution) -> bool,
    ) -> Result<Modification, String> {
        if !carries_placeholder(m) {
            return Ok(m.clone());
        }
        let (_, url, ..) = self
            .shared
            .store
            .request(of)
            .ok_or("no such exchange (or it is too old)")?;
        self.shared.store.resolve_placeholders(m, &url, visible)
    }

    /// Changes whenever anything recorded changes (for viewers that redraw on change).
    pub fn revision(&self) -> u64 {
        self.shared.store.revision()
    }

    pub fn attribution(&self, id: u64) -> Option<Attribution> {
        self.shared.store.attribution(id)
    }

    pub fn get(&self, id: u64, bodies: bool, view: View) -> Option<Exchange> {
        let secrets = self.shared.secrets.read().unwrap().clone();
        self.shared.store.get(id, bodies, view, &secrets)
    }

    /// `owner` = the agent adding it (`None`: the user). `all`: applies to every request of the session, not only
    /// those attributed to the owner's pages.
    pub fn add_rule(&self, rule: Rule, owner: Option<String>, all: bool) -> RuleInfo {
        self.shared.store.add_rule(rule, owner, all)
    }

    pub fn rules(&self, owner: Option<&str>) -> Vec<RuleInfo> {
        self.shared.store.rules(owner)
    }

    pub fn remove_rule(&self, id: u64, owner: Option<&str>) -> bool {
        self.shared.store.remove_rule(id, owner)
    }

    pub fn remove_rules_of(&self, owner: &str) {
        self.shared.store.remove_rules_of(owner)
    }

    /// False if `id` isn't held (any more).
    pub fn resolve(&self, id: u64, decision: Decision) -> bool {
        self.shared.store.release(id, decision)
    }

    /// Sends exchange `of` again, optionally changed; waits up to `timeout` for the whole response. The replay is a
    /// new exchange (returned), attributed like the original but owned by `owner`.
    pub fn replay(
        &self,
        of: u64,
        modification: Option<Modification>,
        owner: Option<String>,
        timeout: Duration,
    ) -> Result<u64, String> {
        let shared = self.shared.clone();
        self.runtime.block_on(async move {
            tokio::time::timeout(timeout, server::replay(shared, of, modification, owner))
                .await
                .map_err(|_| "timed out waiting for the response".to_string())?
        })
    }
}

/// A request the engine itself reported (macOS Web Inspector, D-40) for a host the proxy only tunnels.
#[derive(Debug, Clone, Default)]
pub struct EngineExchange {
    pub method: String,
    pub url: String,
    pub request_headers: Vec<pw_protocol::net::Header>,
    pub request_body: Option<Vec<u8>>,
    pub status: Option<u16>,
    pub response_headers: Vec<pw_protocol::net::Header>,
    /// Decoded already (the engine's view).
    pub response_body: Option<Vec<u8>>,
    pub resource: Option<String>,
}

/// Why [`Proxy::send`] didn't send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// A placeholder that may not resolve there (D-39).
    Forbidden(String),
    Invalid(String),
}

impl Proxy {
    /// A request template with its D-39 placeholders resolved (same fence as `send`), for a request the engine
    /// sends itself (`net.fetch`).
    pub fn resolve_template(
        &self,
        url: &str,
        headers: &[pw_protocol::net::Header],
        body: Option<&str>,
        visible: impl Fn(&Attribution) -> bool,
    ) -> Result<Modification, String> {
        let m = Modification {
            method: None,
            url: Some(url.to_string()),
            set_headers: headers.to_vec(),
            remove_headers: vec![],
            body: body.map(str::to_string),
        };
        if carries_placeholder(&m) {
            self.shared.store.resolve_placeholders(&m, url, visible)
        } else {
            Ok(m)
        }
    }

    /// Sends a new request through the session (data steps) and waits up to `timeout` for the whole
    /// response. Secrets go only as D-39 placeholders in `headers` or query values, resolved for `url` under the
    /// same fence as a modification; the session's cookies are not added on their own. Recorded as a new exchange
    /// owned by `owner`.
    #[allow(clippy::too_many_arguments)]
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[pw_protocol::net::Header],
        body: Option<&str>,
        owner: Option<String>,
        visible: impl Fn(&Attribution) -> bool,
        timeout: Duration,
    ) -> Result<u64, SendError> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(SendError::Invalid(format!("not an http(s) URL: {url}")));
        }
        let m = Modification {
            method: None,
            url: Some(url.to_string()),
            set_headers: headers.to_vec(),
            remove_headers: vec![],
            body: body.map(str::to_string),
        };
        let m = if carries_placeholder(&m) {
            self.shared
                .store
                .resolve_placeholders(&m, url, visible)
                .map_err(SendError::Forbidden)?
        } else {
            m
        };
        let url = m.url.unwrap_or_default();
        let body = bytes::Bytes::from(m.body.unwrap_or_default());
        let who = Attribution {
            owner,
            ..Default::default()
        };
        let shared = self.shared.clone();
        let method = method.to_ascii_uppercase();
        self.runtime.block_on(async move {
            tokio::time::timeout(
                timeout,
                server::send(shared, &method, &url, &m.set_headers, body, who),
            )
            .await
            .map_err(|_| SendError::Invalid("timed out waiting for the response".into()))?
            .map_err(SendError::Invalid)
        })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        // Held requests go on rather than hang when the proxy goes away.
        self.shared.store.release_all();
    }
}

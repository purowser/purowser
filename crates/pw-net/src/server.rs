//! The proxy: `CONNECT` tunnels (decrypted with the session CA, or passed through), plain HTTP inside tunnels or in
//! absolute form, interception rules, and forwarding to the real servers.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use bytes::Bytes;
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::uri::Authority;
use http::{Method, Request, Response, StatusCode, Uri, Version};
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use pw_protocol::net::{Decision, ExchangeState, Header, Mock, Modification, RuleAction, WsStats};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::ca::Ca;
use crate::io::{FrameCounter, Rewind, Tee};
use crate::store::{Attribution, Record, Store, now_ms};
use crate::upstream::{BoxError, HttpClient, Io, ReqBody, connect_tcp};
use crate::{Hooks, NetEvent, RequestMeta};

type Resp = Response<ReqBody>;

pub(crate) struct Shared {
    pub store: Store,
    pub hooks: Arc<dyn Hooks>,
    pub ca: Ca,
    /// Pooled, for requests that don't come through a tunnel (absolute form, replays).
    pub client: HttpClient,
    /// The session's own requests may go out through the host's HTTP client (`Hooks::send`).
    pub platform_client: bool,
    /// Upstream TLS: the platform verifier (plus test roots), offering h2 and HTTP/1.1…
    pub tls: Arc<rustls::ClientConfig>,
    /// …or HTTP/1.1 only, when the page offered nothing else (e.g. for a WebSocket).
    pub tls_h1: Arc<rustls::ClientConfig>,
    pub overrides: Arc<HashMap<String, SocketAddr>>,
    /// Watched by decrypted connections: turning decryption off closes them (after their current request), so the
    /// switch takes effect at once rather than when the engine drops its kept-alive connections.
    pub decrypt: tokio::sync::watch::Sender<bool>,
    pub bodies: AtomicBool,
    pub body_limit: usize,
    pub replay_limit: usize,
    pub hold_timeout_ms: AtomicU64,
    /// Host globs never decrypted (client-certificate sites, …).
    pub excluded: RwLock<Vec<String>>,
    /// Hosts whose pages refused the session's certificate (sites on the engine's HSTS preload list don't accept
    /// a locally trusted CA): tunnelled from then on, so the page's retry loads.
    pub refused: RwLock<std::collections::BTreeSet<String>>,
    /// Page handshakes cut short per host (see `refused`).
    pub handshake_cuts: std::sync::Mutex<HashMap<String, u32>>,
    /// One-shot responses the host staged (`Proxy::stage`): full URL → response. Their hosts are decrypted while
    /// a response is staged for them, whatever the decryption switch says.
    pub staged: std::sync::Mutex<HashMap<String, Mock>>,
    /// Sites a tunnel couldn't be set up to, by `host:port`: when, and why (`Proxy::unreachable`).
    pub unreachable: std::sync::Mutex<HashMap<String, (std::time::Instant, crate::Unreachable)>>,
    /// Values agents see as `⟦pw:secret⟧` (what the user typed through `act.fill_secret`).
    pub secrets: RwLock<Vec<String>>,
}

impl Shared {
    pub fn emit(&self, kind: &'static str, id: u64) {
        // Events go to agents and their journals: masked like what agents see.
        let secrets = self.secrets.read().unwrap().clone();
        let (Some(summary), Some(who)) = (
            self.store.summary(id, crate::View::Agent, &secrets),
            self.store.attribution(id),
        ) else {
            return;
        };
        self.hooks.event(NetEvent {
            kind,
            summary,
            owner: who.owner,
        });
    }

    fn excluded(&self, host: &str) -> bool {
        self.excluded
            .read()
            .unwrap()
            .iter()
            .any(|p| crate::store::glob(p, host))
    }
}

fn body(b: impl Into<Bytes>) -> ReqBody {
    Full::new(b.into()).map_err(|e| match e {}).boxed()
}

fn empty() -> ReqBody {
    Empty::new().map_err(|e| match e {}).boxed()
}

fn text(status: StatusCode, msg: impl Into<String>) -> Resp {
    let mut r = Response::new(body(msg.into()));
    *r.status_mut() = status;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    r
}

/// The names of a request's headers as they were written (a captured request's, an agent's), which a `HeaderMap`
/// keeps only in lower case: the host's HTTP client sends them so (a server on HTTP/1.1 sees the case).
#[derive(Clone, Debug, Default)]
pub(crate) struct WireNames(pub Vec<String>);

impl WireNames {
    fn of(headers: &[Header]) -> Self {
        Self(headers.iter().map(|h| h.name.clone()).collect())
    }

    /// `lower` as it was written, if it was.
    fn name(&self, lower: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|n| n.eq_ignore_ascii_case(lower))
            .map(String::as_str)
    }
}

fn headers_vec(h: &HeaderMap) -> Vec<Header> {
    h.iter()
        .map(|(k, v)| Header::new(k.as_str(), String::from_utf8_lossy(v.as_bytes())))
        .collect()
}

/// Headers that belong to one connection, not to the request (RFC 9110 §7.6.1).
fn strip_hop_by_hop(h: &mut HeaderMap, keep_upgrade: bool) {
    let named: Vec<HeaderName> = h
        .get_all(header::CONNECTION)
        .iter()
        .flat_map(|v| v.to_str().unwrap_or("").split(','))
        .filter_map(|n| HeaderName::from_bytes(n.trim().as_bytes()).ok())
        .collect();
    for n in named {
        if !(keep_upgrade && n == header::UPGRADE) {
            h.remove(n);
        }
    }
    for n in [
        "keep-alive",
        "proxy-connection",
        "proxy-authorization",
        "proxy-authenticate",
        "te",
        "trailer",
    ] {
        h.remove(n);
    }
    h.remove(header::TRANSFER_ENCODING);
    if keep_upgrade {
        h.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    } else {
        h.remove(header::CONNECTION);
        h.remove(header::UPGRADE);
    }
}

/// `host[:port]`, without the scheme's default port.
fn display_authority(scheme: &str, a: &Authority) -> String {
    match (scheme, a.port_u16()) {
        ("https", Some(443)) | ("http", Some(80)) => a.host().to_string(),
        _ => a.as_str().to_string(),
    }
}

pub(crate) async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            continue;
        };
        let s = shared.clone();
        tokio::spawn(async move {
            let svc = service_fn(move |req| outer(req, s.clone()));
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(tcp), svc)
                .with_upgrades()
                .await;
        });
    }
}

/// A request on the connection to the proxy itself: `CONNECT`, or plain HTTP in absolute form.
async fn outer(req: Request<Incoming>, s: Arc<Shared>) -> Result<Resp, BoxError> {
    let Some(authority) = req.uri().authority().cloned() else {
        return Ok(text(
            StatusCode::BAD_REQUEST,
            "this is a proxy: absolute URL or CONNECT expected",
        ));
    };
    if req.method() == Method::CONNECT {
        // Connected before saying yes: an unknown host or a refused connection fails the CONNECT, so the engine
        // reports a load error as it would without a proxy (instead of loading an error page from us).
        let host = authority.host().to_string();
        let port = authority.port_u16().unwrap_or(443);
        let tcp = match connect_tcp(&s.overrides, &host, port).await {
            Ok(t) => t,
            Err(e) => {
                // Kept for whoever reports the load's failure: the engine calls every refused tunnel "the
                // connection was lost".
                let why = crate::upstream::unreachable(&e);
                let mut all = s.unreachable.lock().unwrap_or_else(|e| e.into_inner());
                if all.len() >= 256 {
                    all.clear();
                }
                all.insert(
                    format!("{}:{port}", host.to_ascii_lowercase()),
                    (std::time::Instant::now(), why),
                );
                drop(all);
                failed_tunnel(&s, &authority, false, e.to_string());
                return Ok(text(
                    StatusCode::BAD_GATEWAY,
                    format!("Purowser proxy: {e}"),
                ));
            }
        };
        tokio::spawn(async move {
            if let Ok(up) = hyper::upgrade::on(req).await {
                tunnel(TokioIo::new(up), authority, tcp, s).await;
            }
        });
        return Ok(Response::new(empty()));
    }
    exchange(req, "http", authority, s, None).await
}

/// A tunnel that never carried a request: the server was unreachable, or its certificate was refused.
fn failed_tunnel(s: &Shared, authority: &Authority, decrypted: bool, error: String) {
    let origin = format!("https://{}/", display_authority("https", authority));
    let who = s.hooks.attribute(&RequestMeta {
        method: "CONNECT",
        url: &origin,
        headers: &HeaderMap::new(),
    });
    let id = s.store.insert(|id| {
        let mut r = record(
            id,
            "CONNECT",
            authority.as_str().to_string(),
            None,
            decrypted,
            who,
            vec![],
        );
        r.state = ExchangeState::Failed;
        r.error = Some(error);
        r.duration_ms = Some(0);
        r
    });
    s.emit("net.response", id);
}

async fn tunnel(
    mut io: TokioIo<hyper::upgrade::Upgraded>,
    authority: Authority,
    tcp: tokio::net::TcpStream,
    s: Arc<Shared>,
) {
    let mut first = [0u8; 1];
    let Ok(1) = io.read(&mut first).await else {
        return;
    };
    let io = Rewind::new(Bytes::copy_from_slice(&first), io);
    let host = authority.host().to_string();
    let port = authority.port_u16().unwrap_or(443);
    // 0x16: a TLS handshake record.
    if first[0] != 0x16 {
        let Ok(sender) = handshake(Io::Plain(tcp), false).await else {
            return;
        };
        let up = Arc::new(TunnelUpstream::new(false, false, host, port, sender));
        return serve_inner(TokioIo::new(io), "http", authority, s, up).await;
    }
    let staged_here = s.staged.lock().unwrap().keys().any(|u| {
        u.starts_with(&format!(
            "https://{}/",
            display_authority("https", &authority)
        ))
    });
    if !staged_here
        && (!*s.decrypt.borrow() || s.excluded(&host) || s.refused.read().unwrap().contains(&host))
    {
        return passthrough(io, authority, tcp, s).await;
    }
    // The page's hello first: the server is offered only the protocols the page offered (a WebSocket connection
    // offers HTTP/1.1 alone, and can't be upgraded over h2).
    let Ok(start) =
        tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), io).await
    else {
        return;
    };
    let page_h2 = start
        .client_hello()
        .alpn()
        .is_some_and(|mut a| a.any(|p| p == b"h2"));
    // Then the server: its certificate is checked here, and the protocol it picks is the one offered to the page.
    let name = match rustls::pki_types::ServerName::try_from(host.clone()) {
        Ok(n) => n,
        Err(e) => return failed_tunnel(&s, &authority, true, e.to_string()),
    };
    let tls = if page_h2 {
        s.tls.clone()
    } else {
        s.tls_h1.clone()
    };
    let up_tls = match tokio_rustls::TlsConnector::from(tls)
        .connect(name, tcp)
        .await
    {
        Ok(t) => t,
        // The page's handshake then fails too (the tunnel closes): a TLS error, as without the proxy.
        Err(e) => return failed_tunnel(&s, &authority, true, format!("TLS with {host}: {e}")),
    };
    let h2 = up_tls.get_ref().1.alpn_protocol() == Some(b"h2");
    let Ok(sender) = handshake(Io::Tls(Box::new(up_tls)), h2).await else {
        return;
    };
    let Ok(config) = s.ca.server_config(&host, h2) else {
        return;
    };
    let down = match start.into_stream(config).await {
        Ok(d) => d,
        Err(e) => {
            // The page refused our certificate for this host: with an alert, or (WebKit on HSTS preload hosts) by
            // closing mid-handshake, which it then retries. Twice is not a fluke: tunnel the host from then on.
            let alert = e
                .get_ref()
                .and_then(|e| e.downcast_ref::<rustls::Error>())
                .is_some_and(|e| matches!(e, rustls::Error::AlertReceived(_)));
            let eof = e.kind() == std::io::ErrorKind::UnexpectedEof;
            if alert || eof {
                let mut cut = s.handshake_cuts.lock().unwrap();
                let n = cut.entry(host.clone()).or_default();
                *n += 1;
                if alert || *n >= 2 {
                    cut.remove(&host);
                    s.refused.write().unwrap().insert(host);
                }
            }
            return;
        }
    };
    let up = Arc::new(TunnelUpstream::new(true, page_h2, host, port, sender));
    serve_inner(TokioIo::new(down), "https", authority, s, up).await;
}

/// The connection to the server behind one tunnel; reopened when the server closes it.
pub(crate) struct TunnelUpstream {
    https: bool,
    /// May speak h2 to the server (the page offered it).
    h2_ok: bool,
    host: String,
    port: u16,
    current: tokio::sync::Mutex<Option<Sender>>,
}

pub(crate) enum Sender {
    H1(hyper::client::conn::http1::SendRequest<ReqBody>),
    H2(hyper::client::conn::http2::SendRequest<ReqBody>),
}

async fn handshake(io: Io, h2: bool) -> Result<Sender, String> {
    let io = TokioIo::new(io);
    if h2 {
        let (send, conn) = hyper::client::conn::http2::handshake(TokioExecutor::new(), io)
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(conn);
        Ok(Sender::H2(send))
    } else {
        let (send, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| e.to_string())?;
        tokio::spawn(conn.with_upgrades());
        Ok(Sender::H1(send))
    }
}

impl TunnelUpstream {
    fn new(https: bool, h2_ok: bool, host: String, port: u16, sender: Sender) -> Self {
        Self {
            https,
            h2_ok,
            host,
            port,
            current: tokio::sync::Mutex::new(Some(sender)),
        }
    }

    async fn reconnect(&self, s: &Shared) -> Result<Sender, String> {
        let tcp = connect_tcp(&s.overrides, &self.host, self.port)
            .await
            .map_err(|e| e.to_string())?;
        if !self.https {
            return handshake(Io::Plain(tcp), false).await;
        }
        let name = rustls::pki_types::ServerName::try_from(self.host.clone())
            .map_err(|e| e.to_string())?;
        let config = if self.h2_ok {
            s.tls.clone()
        } else {
            s.tls_h1.clone()
        };
        let tls = tokio_rustls::TlsConnector::from(config)
            .connect(name, tcp)
            .await
            .map_err(|e| format!("TLS with {}: {e}", self.host))?;
        let h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
        handshake(Io::Tls(Box::new(tls)), h2).await
    }

    /// `req` carries an absolute URI; it is sent in the form the connection speaks.
    async fn send(
        &self,
        s: &Shared,
        mut req: Request<ReqBody>,
    ) -> Result<Response<Incoming>, String> {
        let mut guard = self.current.lock().await;
        let usable = match guard.as_mut() {
            Some(Sender::H1(x)) => x.ready().await.is_ok(),
            Some(Sender::H2(x)) => x.ready().await.is_ok(),
            None => false,
        };
        if !usable {
            *guard = Some(self.reconnect(s).await?);
        }
        match guard.as_mut().expect("connected") {
            Sender::H2(x) => {
                let mut x = x.clone();
                drop(guard);
                req.headers_mut().remove(header::HOST);
                x.send_request(req).await.map_err(|e| error_chain(&e))
            }
            Sender::H1(x) => {
                if !req.headers().contains_key(header::HOST)
                    && let Some(a) = req.uri().authority()
                {
                    let scheme = if self.https { "https" } else { "http" };
                    if let Ok(v) = HeaderValue::from_str(&display_authority(scheme, a)) {
                        req.headers_mut().insert(header::HOST, v);
                    }
                }
                let pq = req
                    .uri()
                    .path_and_query()
                    .map_or("/", |p| p.as_str())
                    .to_string();
                *req.uri_mut() = pq
                    .parse()
                    .map_err(|e: http::uri::InvalidUri| e.to_string())?;
                // Held across the response head: HTTP/1.1 is one request at a time per connection.
                x.send_request(req).await.map_err(|e| error_chain(&e))
            }
        }
    }
}

async fn serve_inner<I>(
    io: I,
    scheme: &'static str,
    authority: Authority,
    s: Arc<Shared>,
    up: Arc<TunnelUpstream>,
) where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let mut decrypt = s.decrypt.subscribe();
    let svc = service_fn(move |req| {
        exchange(req, scheme, authority.clone(), s.clone(), Some(up.clone()))
    });
    let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
    let conn = builder.serve_connection_with_upgrades(io, svc);
    tokio::pin!(conn);
    let mut closing = false;
    loop {
        tokio::select! {
            _ = conn.as_mut() => return,
            changed = decrypt.changed(), if scheme == "https" && !closing => {
                if changed.is_err() || !*decrypt.borrow() {
                    closing = true;
                    conn.as_mut().graceful_shutdown();
                }
            }
        }
    }
}

/// A TLS tunnel not decrypted: recorded as one `CONNECT` exchange with its sizes.
async fn passthrough<T>(
    mut io: T,
    authority: Authority,
    mut up: tokio::net::TcpStream,
    s: Arc<Shared>,
) where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let target = authority.as_str().to_string();
    let origin = format!("https://{}/", display_authority("https", &authority));
    let who = s.hooks.attribute(&RequestMeta {
        method: "CONNECT",
        url: &origin,
        headers: &HeaderMap::new(),
    });
    let id = s
        .store
        .insert(|id| record(id, "CONNECT", target.clone(), None, false, who, vec![]));
    s.emit("net.request", id);
    // Decryption turned on later closes the tunnel: the engine pools connections across tabs, so an open tunnel
    // would otherwise keep a host undecrypted for as long as it lives (minutes for h2). The engine reconnects, and
    // the new connection is decrypted. Hosts that stay tunnelled anyway (excluded, refused) are left alone.
    let host = authority.host().to_string();
    let mut decrypt = s.decrypt.subscribe();
    let result = {
        let copy = tokio::io::copy_bidirectional(&mut io, &mut up);
        tokio::pin!(copy);
        loop {
            tokio::select! {
                r = &mut copy => break r.map_err(|e| e.to_string()),
                changed = decrypt.changed() => {
                    let on = changed.is_ok()
                        && *decrypt.borrow()
                        && !s.excluded(&host)
                        && !s.refused.read().unwrap().contains(&host);
                    if on {
                        break Err("closed: decryption was turned on".to_string());
                    }
                    if changed.is_err() {
                        break (&mut copy).await.map_err(|e| e.to_string());
                    }
                }
            }
        }
    };
    s.store.update(id, |r| {
        r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
        match result {
            Ok((sent, received)) => {
                r.request_size = sent;
                r.response_size = received;
                r.state = ExchangeState::Done;
            }
            Err(e) => {
                r.state = ExchangeState::Failed;
                r.error = Some(e);
            }
        }
    });
    s.emit("net.response", id);
}

pub(crate) fn record(
    id: u64,
    method: &str,
    url: String,
    resource: Option<String>,
    decrypted: bool,
    who: Attribution,
    request_headers: Vec<Header>,
) -> Record {
    Record {
        id,
        ts: now_ms(),
        started: Instant::now(),
        method: method.to_string(),
        url,
        resource,
        decrypted,
        attribution: who,
        request_headers,
        request_body: Bytes::new(),
        request_size: 0,
        request_truncated: false,
        state: ExchangeState::Pending,
        status: None,
        response_headers: vec![],
        response_body: None,
        response_size: 0,
        response_truncated: false,
        duration_ms: None,
        error: None,
        rule: None,
        ws: None,
        replay_of: None,
    }
}

fn is_upgrade(req: &Request<Incoming>) -> bool {
    req.version() == Version::HTTP_11 && req.headers().contains_key(header::UPGRADE)
}

/// One request whose content the proxy can see.
async fn exchange(
    mut req: Request<Incoming>,
    scheme: &'static str,
    authority: Authority,
    s: Arc<Shared>,
    tunnel: Option<Arc<TunnelUpstream>>,
) -> Result<Resp, BoxError> {
    let upgrade = is_upgrade(&req).then(|| hyper::upgrade::on(&mut req));
    let (mut parts, incoming) = req.into_parts();
    let path = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".into());
    let url = format!("{scheme}://{}{path}", display_authority(scheme, &authority));
    let method = parts.method.to_string();
    let who = s.hooks.attribute(&RequestMeta {
        method: &method,
        url: &url,
        headers: &parts.headers,
    });
    let resource = parts
        .headers
        .get("sec-fetch-dest")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let decrypted = true;
    let headers = headers_vec(&parts.headers);
    let id = s.store.insert(|id| {
        record(
            id,
            &method,
            url.clone(),
            resource,
            decrypted,
            who.clone(),
            headers,
        )
    });
    s.emit("net.request", id);
    let mut body: ReqBody = Tee::new(incoming, s.clone(), id, true, true, s.replay_limit).boxed();

    let staged = s.staged.lock().unwrap().remove(&url);
    if let Some(mock) = staged {
        s.store.update(id, |r| r.rule = Some("fulfilled".into()));
        return Ok(fulfill(&s, id, &mock));
    }
    if let Some((_rule, _owner, action)) = s.store.matching(&method, &url, &who) {
        let note = |r: &str| {
            let r = r.to_string();
            s.store.update(id, move |rec| rec.rule = Some(r));
        };
        match action {
            RuleAction::Drop => {
                note("dropped");
                return Err(dropped(&s, id));
            }
            RuleAction::Fulfill(mock) => {
                note("fulfilled");
                return Ok(fulfill(&s, id, &mock));
            }
            RuleAction::Modify(m) => {
                note("modified");
                body = modify(&s, id, &mut parts, body, &m).await;
            }
            RuleAction::Hold => {
                note("held");
                // The whole body, so a decision can change it.
                let bytes = body
                    .collect()
                    .await
                    .map(|b| b.to_bytes())
                    .unwrap_or_default();
                body = self::body(bytes);
                s.store.update(id, |r| r.state = ExchangeState::Held);
                let rx = s.store.hold(id);
                s.emit("net.held", id);
                let wait = Duration::from_millis(s.hold_timeout_ms.load(Ordering::Relaxed));
                let decision = match tokio::time::timeout(wait, rx).await {
                    Ok(Ok(d)) => d,
                    _ => {
                        s.store.forget_hold(id);
                        Decision::Continue(Modification::default())
                    }
                };
                s.store.update(id, |r| r.state = ExchangeState::Pending);
                match decision {
                    Decision::Continue(m) => body = modify(&s, id, &mut parts, body, &m).await,
                    Decision::Drop => return Err(dropped(&s, id)),
                    Decision::Fulfill(mock) => return Ok(fulfill(&s, id, &mock)),
                }
            }
        }
    }

    parts.uri = format!(
        "{scheme}://{authority}{}",
        parts.uri.path_and_query().map_or("/", |p| p.as_str())
    )
    .parse::<Uri>()?;
    parts.version = Version::HTTP_11;
    strip_hop_by_hop(&mut parts.headers, upgrade.is_some());
    if upgrade.is_some() {
        body = empty();
    }
    let sent = Request::from_parts(parts, body);
    let resp = match &tunnel {
        Some(t) => t.send(&s, sent).await,
        None => s.client.request(sent).await.map_err(|e| error_chain(&e)),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(msg) => {
            s.store.update(id, |r| {
                r.state = ExchangeState::Failed;
                r.error = Some(msg.clone());
                r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
            });
            s.emit("net.response", id);
            return Ok(text(
                StatusCode::BAD_GATEWAY,
                format!("Purowser proxy: {msg}"),
            ));
        }
    };
    let (mut rparts, rbody) = resp.into_parts();
    let status = rparts.status;
    let switching = status == StatusCode::SWITCHING_PROTOCOLS;
    let response_headers = headers_vec(&rparts.headers);
    s.store.update(id, |r| {
        r.status = Some(status.as_u16());
        r.response_headers = response_headers;
    });
    if let (true, Some(down)) = (switching, upgrade) {
        let mut upstream = Response::from_parts(rparts, rbody);
        let up = hyper::upgrade::on(&mut upstream);
        let (mut rparts, _) = upstream.into_parts();
        let s2 = s.clone();
        s.store.update(id, |r| {
            r.ws = Some(WsStats {
                open: true,
                ..Default::default()
            })
        });
        s.emit("net.ws", id);
        tokio::spawn(async move {
            if let (Ok(down), Ok(up)) = (down.await, up.await) {
                websocket(TokioIo::new(down), TokioIo::new(up), id, s2).await;
            }
        });
        strip_hop_by_hop(&mut rparts.headers, true);
        return Ok(Response::from_parts(rparts, empty()));
    }
    strip_hop_by_hop(&mut rparts.headers, false);
    let keep = s.bodies.load(Ordering::Relaxed);
    let tee = Tee::new(rbody, s.clone(), id, false, keep, s.body_limit);
    Ok(Response::from_parts(rparts, tee.boxed()))
}

fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![e.to_string()];
    let mut src = e.source();
    while let Some(s) = src {
        let t = s.to_string();
        if !parts.iter().any(|p| p.contains(&t)) {
            parts.push(t);
        }
        src = s.source();
    }
    parts.join(": ")
}

fn dropped(s: &Shared, id: u64) -> BoxError {
    s.store.update(id, |r| {
        r.state = ExchangeState::Failed;
        r.error = Some("dropped by an interception rule".into());
        r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
    });
    s.emit("net.response", id);
    "dropped by an interception rule".into()
}

fn fulfill(s: &Shared, id: u64, mock: &Mock) -> Resp {
    let bytes: Bytes = match (&mock.body_base64, &mock.body) {
        (Some(b), _) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .unwrap_or_default()
            .into(),
        (None, Some(t)) => Bytes::from(t.clone()),
        (None, None) => Bytes::new(),
    };
    let mut r = Response::new(body(bytes.clone()));
    *r.status_mut() = StatusCode::from_u16(mock.status).unwrap_or(StatusCode::OK);
    for h in &mock.headers {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(h.name.as_bytes()),
            HeaderValue::from_str(&h.value),
        ) {
            r.headers_mut().append(n, v);
        }
    }
    let headers = headers_vec(r.headers());
    let keep = s.bodies.load(Ordering::Relaxed);
    let size = bytes.len() as u64;
    if keep {
        let kept = bytes.slice(..bytes.len().min(s.body_limit));
        s.store
            .set_body(id, false, kept, size, bytes.len() > s.body_limit);
    }
    s.store.update(id, |rec| {
        rec.status = Some(mock.status);
        rec.response_headers = headers;
        rec.response_size = size;
        rec.state = ExchangeState::Done;
        rec.duration_ms = Some(rec.started.elapsed().as_millis() as u64);
    });
    s.emit("net.response", id);
    r
}

/// Applies `m` to the request about to be sent, and records the request as sent.
async fn modify(
    s: &Shared,
    id: u64,
    parts: &mut http::request::Parts,
    body: ReqBody,
    m: &Modification,
) -> ReqBody {
    if let Some(method) = m
        .method
        .as_deref()
        .and_then(|v| Method::from_bytes(v.as_bytes()).ok())
    {
        parts.method = method;
    }
    if let Some(pq) = m
        .url
        .as_deref()
        .and_then(|u| u.parse::<Uri>().ok())
        .and_then(|u| u.path_and_query().cloned())
    {
        let mut uri = parts.uri.clone().into_parts();
        uri.path_and_query = Some(pq);
        if let Ok(u) = Uri::from_parts(uri) {
            parts.uri = u;
        }
    }
    for name in &m.remove_headers {
        parts.headers.remove(name.as_str());
    }
    for h in &m.set_headers {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(h.name.as_bytes()),
            HeaderValue::from_str(&h.value),
        ) {
            parts.headers.insert(n, v);
        }
    }
    let body = match &m.body {
        Some(b) => {
            parts.headers.remove(header::TRANSFER_ENCODING);
            parts
                .headers
                .insert(header::CONTENT_LENGTH, HeaderValue::from(b.len()));
            s.store
                .set_body(id, true, Bytes::from(b.clone()), b.len() as u64, false);
            self::body(b.clone())
        }
        None => body,
    };
    let (method, path, headers) = (
        parts.method.to_string(),
        parts.uri.path_and_query().map(|p| p.as_str().to_string()),
        headers_vec(&parts.headers),
    );
    s.store.update(id, |r| {
        r.method = method;
        if let (Some(path), Ok(u)) = (path, r.url.parse::<Uri>()) {
            r.url = format!(
                "{}://{}{path}",
                u.scheme_str().unwrap_or("https"),
                u.authority().map_or("", |a| a.as_str())
            );
        }
        r.request_headers = headers;
    });
    body
}

/// Both directions of an upgraded WebSocket, counting frames.
async fn websocket<A, B>(down: A, up: B, id: u64, s: Arc<Shared>)
where
    A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    B: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut dr, mut dw) = tokio::io::split(down);
    let (mut ur, mut uw) = tokio::io::split(up);
    let sent = tokio::spawn(async move {
        let mut c = FrameCounter::default();
        let mut buf = vec![0u8; 16 * 1024];
        while let Ok(n) = dr.read(&mut buf).await {
            if n == 0 || uw.write_all(&buf[..n]).await.is_err() {
                break;
            }
            c.feed(&buf[..n]);
        }
        let _ = uw.shutdown().await;
        c
    });
    let mut received = FrameCounter::default();
    let mut buf = vec![0u8; 16 * 1024];
    while let Ok(n) = ur.read(&mut buf).await {
        if n == 0 || dw.write_all(&buf[..n]).await.is_err() {
            break;
        }
        received.feed(&buf[..n]);
    }
    let _ = dw.shutdown().await;
    let sent = sent.await.unwrap_or_default();
    s.store.update(id, |r| {
        r.ws = Some(WsStats {
            sent_frames: sent.frames,
            received_frames: received.frames,
            sent_bytes: sent.bytes,
            received_bytes: received.bytes,
            open: false,
        });
        r.state = ExchangeState::Done;
        r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
    });
    s.emit("net.ws", id);
}

/// Sends a captured request again (optionally changed); waits for the whole response.
pub(crate) async fn replay(
    s: Arc<Shared>,
    of: u64,
    m: Option<Modification>,
    owner: Option<String>,
) -> Result<u64, String> {
    let (method, url, headers, req_body, truncated) = s
        .store
        .request(of)
        .ok_or("no such exchange (or it is too old)")?;
    if method == "CONNECT" {
        return Err("a tunnel that wasn't decrypted can't be replayed".into());
    }
    if truncated {
        return Err("the request body was too large to keep, so it can't be replayed".into());
    }
    let mut builder = Request::builder().method(method.as_str()).uri(url.as_str());
    for h in &headers {
        let name = h.name.to_ascii_lowercase();
        // The host's client writes the captured `Accept-Language` itself, in the place the engine's request had it
        // (one set by hand lands elsewhere and moves others with it); a modification's own value still goes.
        let loaders = matches!(name.as_str(), "host" | "content-length")
            || (name == "accept-language" && s.platform_client);
        if !loaders {
            builder = builder.header(h.name.as_str(), h.value.as_str());
        }
    }
    let req = builder.body(()).map_err(|e| e.to_string())?;
    let (mut parts, ()) = req.into_parts();
    parts.extensions.insert(WireNames::of(&headers));
    let who = s
        .store
        .attribution(of)
        .map(|a| Attribution { owner, ..a })
        .unwrap_or_default();
    let resource = parts
        .headers
        .get("sec-fetch-dest")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let id = s.store.insert(|id| {
        let mut r = record(
            id,
            &method,
            url.clone(),
            resource,
            true,
            who,
            headers_vec(&parts.headers),
        );
        r.replay_of = Some(of);
        r
    });
    s.store
        .set_body(id, true, req_body.clone(), req_body.len() as u64, false);
    s.emit("net.request", id);
    let mut body = self::body(req_body);
    if let Some(m) = &m {
        body = modify(&s, id, &mut parts, body, m).await;
    }
    dispatch(s, id, parts, body).await
}

/// Sends a new request through the session's client (data steps); `headers` hold resolved values. Recorded
/// like a replay, owned by `who.owner`.
pub(crate) async fn send(
    s: Arc<Shared>,
    method: &str,
    url: &str,
    headers: &[Header],
    req_body: Bytes,
    who: Attribution,
) -> Result<u64, String> {
    let mut builder = Request::builder().method(method).uri(url);
    for h in headers {
        if !matches!(
            h.name.to_ascii_lowercase().as_str(),
            "host" | "content-length"
        ) {
            builder = builder.header(h.name.as_str(), h.value.as_str());
        }
    }
    // Like the session's pages: some APIs refuse requests without a browser's User-Agent (crates.io). The host's
    // client writes `Accept-Language` itself, in the place the engine's requests have it (one set by hand goes
    // elsewhere, and moves others with it).
    for name in ["user-agent", "accept-language"] {
        if name == "accept-language" && s.platform_client {
            continue;
        }
        if !headers.iter().any(|h| h.name.eq_ignore_ascii_case(name))
            && let Some(v) = s.store.latest_header(name)
        {
            builder = builder.header(name, v);
        }
    }
    let req = builder.body(()).map_err(|e| e.to_string())?;
    let (mut parts, ()) = req.into_parts();
    parts.extensions.insert(WireNames::of(headers));
    let id = s.store.insert(|id| {
        record(
            id,
            method,
            url.to_string(),
            None,
            true,
            who,
            headers_vec(&parts.headers),
        )
    });
    s.store
        .set_body(id, true, req_body.clone(), req_body.len() as u64, false);
    s.emit("net.request", id);
    dispatch(s, id, parts, self::body(req_body)).await
}

/// Sends a recorded request and records its response (whole body kept: it is what was asked for).
async fn dispatch(
    s: Arc<Shared>,
    id: u64,
    mut parts: http::request::Parts,
    body: ReqBody,
) -> Result<u64, String> {
    strip_hop_by_hop(&mut parts.headers, false);
    // The host's HTTP client first, where it has one: a server then sees the browser's own connection, not ours.
    let body = if s.platform_client {
        let bytes = match body.collect().await {
            Ok(b) => b.to_bytes(),
            Err(e) => return Err(e.to_string()),
        };
        let written = parts
            .extensions
            .get::<WireNames>()
            .cloned()
            .unwrap_or_default();
        let outgoing = crate::Outgoing {
            method: parts.method.as_str().to_string(),
            url: parts.uri.to_string(),
            headers: parts
                .headers
                .iter()
                .map(|(k, v)| {
                    (
                        written.name(k.as_str()).unwrap_or(k.as_str()).to_string(),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect(),
            body: bytes.clone(),
        };
        let hooks = s.hooks.clone();
        let sent = tokio::task::spawn_blocking(move || hooks.send(&outgoing))
            .await
            .map_err(|e| e.to_string())?;
        match sent {
            Some(Ok(resp)) => {
                let size = resp.body.len() as u64;
                let truncated = resp.body.len() > s.body_limit;
                let kept = resp.body.slice(..resp.body.len().min(s.body_limit));
                s.store.update(id, |r| {
                    r.status = Some(resp.status);
                    r.response_headers = resp
                        .headers
                        .iter()
                        .map(|(k, v)| Header::new(k.as_str(), v.as_str()))
                        .collect();
                });
                s.store.set_body(id, false, kept, size, truncated);
                s.store.update(id, |r| {
                    r.response_size = size;
                    r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
                    r.state = ExchangeState::Done;
                });
                s.emit("net.response", id);
                return Ok(id);
            }
            Some(Err(msg)) => {
                s.store.update(id, |r| {
                    r.state = ExchangeState::Failed;
                    r.error = Some(msg.clone());
                });
                s.emit("net.response", id);
                return Ok(id);
            }
            None => self::body(bytes),
        }
    } else {
        body
    };
    let resp = match s.client.request(Request::from_parts(parts, body)).await {
        Ok(r) => r,
        Err(e) => {
            let msg = error_chain(&e);
            s.store.update(id, |r| {
                r.state = ExchangeState::Failed;
                r.error = Some(msg.clone());
            });
            s.emit("net.response", id);
            return Ok(id);
        }
    };
    let (rparts, rbody) = resp.into_parts();
    let response_headers = headers_vec(&rparts.headers);
    s.store.update(id, |r| {
        r.status = Some(rparts.status.as_u16());
        r.response_headers = response_headers;
    });
    let tee = Tee::new(rbody, s.clone(), id, false, true, s.body_limit);
    let _ = tee.collect().await;
    Ok(id)
}

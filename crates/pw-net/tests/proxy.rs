//! The proxy end to end over real sockets: an HTTPS fixture with its own CA (only the proxy trusts it), and a
//! client that, like a session's pages, reaches it through `CONNECT` and trusts only the session CA.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use pw_net::{Attribution, Config, Hooks, NetEvent, Proxy, RequestMeta, View};
use pw_protocol::net::{Decision, ExchangeState, Header, Mock, Modification, Rule, RuleAction};
use pw_protocol::types::PageId;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

// ── Fixture ─────────────────────────────────────────────────────────────────────────────────────────────────

type Seen = Arc<Mutex<Vec<String>>>;

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

struct Fixture {
    addr: SocketAddr,
    plain: SocketAddr,
    ca: Vec<u8>,
    seen: Seen,
}

async fn fixture_service(
    req: Request<Incoming>,
    seen: Seen,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    let path = req.uri().path().to_string();
    let marker = req
        .headers()
        .get("x-test")
        .map(|v| format!(" x-test={}", v.to_str().unwrap()))
        .unwrap_or_default();
    let method = req.method().to_string();
    if path == "/ws" {
        let key = req.headers()["sec-websocket-key"]
            .to_str()
            .unwrap()
            .to_string();
        seen.lock().unwrap().push("GET /ws".into());
        let mut req = req;
        tokio::spawn(async move {
            let mut up = TokioIo::new(hyper::upgrade::on(&mut req).await.unwrap());
            // Echo one frame (masked from the client, sent back unmasked), then close.
            let mut h = [0u8; 2];
            up.read_exact(&mut h).await.unwrap();
            let n = (h[1] & 0x7f) as usize;
            let mut mask = [0u8; 4];
            up.read_exact(&mut mask).await.unwrap();
            let mut data = vec![0u8; n];
            up.read_exact(&mut data).await.unwrap();
            let text: Vec<u8> = data
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ mask[i % 4])
                .collect();
            let mut out = vec![0x81, n as u8];
            out.extend(text);
            out.extend([0x88, 0x00]);
            up.write_all(&out).await.unwrap();
            up.shutdown().await.ok();
        });
        let accept = websocket_accept(&key);
        return Ok(Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header("upgrade", "websocket")
            .header("connection", "upgrade")
            .header("sec-websocket-accept", accept)
            .body(Full::new(Bytes::new()))
            .unwrap());
    }
    if let Some(auth) = req.headers().get("authorization") {
        seen.lock()
            .unwrap()
            .push(format!("auth {path} {}", auth.to_str().unwrap()));
    }
    let body = req.into_body().collect().await?.to_bytes();
    seen.lock().unwrap().push(format!(
        "{method} {path}{marker}{}",
        if body.is_empty() {
            String::new()
        } else {
            format!(" body={}", String::from_utf8_lossy(&body))
        }
    ));
    let text = match path.as_str() {
        "/big" => "x".repeat(100_000),
        p => format!("hello {p}"),
    };
    Ok(Response::builder()
        .header("set-cookie", "sid=secret-session")
        .body(Full::new(Bytes::from(text)))
        .unwrap())
}

fn websocket_accept(key: &str) -> String {
    use base64::Engine as _;
    let mut sha = Sha1::default();
    sha.update(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sha.digest())
}

/// Minimal SHA-1 (WebSocket accept key only; test code).
#[derive(Default)]
struct Sha1 {
    data: Vec<u8>,
}

impl Sha1 {
    fn update(&mut self, d: &[u8]) {
        self.data.extend_from_slice(d);
    }
    fn digest(&self) -> [u8; 20] {
        let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
        let mut m = self.data.clone();
        let bits = (m.len() as u64) * 8;
        m.push(0x80);
        while m.len() % 64 != 56 {
            m.push(0);
        }
        m.extend(bits.to_be_bytes());
        for chunk in m.chunks(64) {
            let mut w = [0u32; 80];
            for i in 0..16 {
                w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
            }
            for i in 16..80 {
                w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
            }
            let [mut a, mut b, mut c, mut d, mut e] = h;
            for (i, wi) in w.iter().enumerate() {
                let (f, k) = match i {
                    0..=19 => ((b & c) | (!b & d), 0x5A827999),
                    20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                    _ => (b ^ c ^ d, 0xCA62C1D6),
                };
                let t = a
                    .rotate_left(5)
                    .wrapping_add(f)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(*wi);
                e = d;
                d = c;
                c = b.rotate_left(30);
                b = a;
                a = t;
            }
            for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
                *x = x.wrapping_add(y);
            }
        }
        let mut out = [0u8; 20];
        for (i, x) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
        }
        out
    }
}

fn mint(
    host: &str,
) -> (
    Vec<u8>,
    Vec<CertificateDer<'static>>,
    PrivateKeyDer<'static>,
) {
    let mut ca_params = rcgen::CertificateParams::default();
    ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Fixture CA");
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = rcgen::Issuer::new(ca_params, ca_key);
    let key = rcgen::KeyPair::generate().unwrap();
    let leaf = rcgen::CertificateParams::new(vec![host.to_string()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    (
        ca_cert.der().to_vec(),
        vec![leaf.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
    )
}

async fn start_fixture() -> Fixture {
    let seen: Seen = Default::default();
    let (ca, chain, key) = mint("fixture.test");
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let tls = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (addr, plain_addr) = (tls.local_addr().unwrap(), plain.local_addr().unwrap());
    let s = seen.clone();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = tls.accept().await.unwrap();
            let (acceptor, s) = (acceptor.clone(), s.clone());
            tokio::spawn(async move {
                let Ok(io) = acceptor.accept(tcp).await else {
                    return;
                };
                let svc = service_fn(move |r| fixture_service(r, s.clone()));
                let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                    .serve_connection_with_upgrades(TokioIo::new(io), svc)
                    .await;
            });
        }
    });
    let s = seen.clone();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = plain.accept().await.unwrap();
            let s = s.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |r| fixture_service(r, s.clone()));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(tcp), svc)
                    .await;
            });
        }
    });
    Fixture {
        addr,
        plain: plain_addr,
        ca,
        seen,
    }
}

// ── Proxy under test ────────────────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct TestHooks {
    events: Mutex<Vec<(String, u64, Option<String>)>>,
    urls: Mutex<Vec<String>>,
}

impl Hooks for TestHooks {
    /// Requests whose path contains `/mine` belong to agent `a1`'s page.
    fn attribute(&self, r: &RequestMeta<'_>) -> Attribution {
        if r.url.contains("/mine") {
            Attribution {
                page: Some(PageId("p1.1".into())),
                owner: Some("a1".into()),
                action: None,
            }
        } else {
            Attribution::default()
        }
    }
    fn event(&self, e: NetEvent) {
        self.urls.lock().unwrap().push(e.summary.url.clone());
        self.events
            .lock()
            .unwrap()
            .push((e.kind.to_string(), e.summary.id, e.owner));
    }
}

struct Setup {
    rt: tokio::runtime::Runtime,
    fx: Fixture,
    proxy: Proxy,
    hooks: Arc<TestHooks>,
    _dir: TempDir,
}

struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(name: &str, trust_fixture: bool) -> Setup {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fx = rt.block_on(start_fixture());
    let dir = std::env::temp_dir().join(format!("pw-net-{name}-{}", std::process::id()));
    let mut config = Config::new(&dir);
    config.decrypt = true;
    config.bodies = true;
    config.hold_timeout = Duration::from_millis(1500);
    config.host_overrides = HashMap::from([
        ("fixture.test:443".to_string(), fx.addr),
        ("fixture.test:80".to_string(), fx.plain),
    ]);
    if trust_fixture {
        config.extra_roots = vec![fx.ca.clone()];
    }
    let hooks = Arc::new(TestHooks::default());
    let proxy = Proxy::start(config, hooks.clone()).unwrap();
    Setup {
        rt,
        fx,
        proxy,
        hooks,
        _dir: TempDir(dir),
    }
}

/// A connection like a page's: `CONNECT` through the proxy, then TLS trusting only `roots`.
async fn connect(
    proxy_port: u16,
    roots: &[Vec<u8>],
    alpn: &[&[u8]],
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, String> {
    let mut tcp = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
    tcp.write_all(b"CONNECT fixture.test:443 HTTP/1.1\r\nHost: fixture.test:443\r\n\r\n")
        .await
        .unwrap();
    let mut buf = vec![0u8; 1024];
    let mut got = Vec::new();
    while !got.ends_with(b"\r\n\r\n") {
        let n = tcp.read(&mut buf).await.unwrap();
        assert!(n > 0, "proxy closed during CONNECT");
        got.extend_from_slice(&buf[..n]);
    }
    assert!(
        got.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&got)
    );
    let mut store = rustls::RootCertStore::empty();
    for r in roots {
        store.add(CertificateDer::from(r.clone())).unwrap();
    }
    let mut config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(store)
        .with_no_client_auth();
    config.alpn_protocols = alpn.iter().map(|a| a.to_vec()).collect();
    tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("fixture.test").unwrap(), tcp)
        .await
        .map_err(|e| e.to_string())
}

type Sender = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

async fn h1(proxy: &Proxy) -> Sender {
    let tls = connect(proxy.port(), &[proxy.ca_der()], &[b"http/1.1"])
        .await
        .unwrap();
    let (send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn.with_upgrades());
    send
}

async fn get(
    send: &mut Sender,
    method: &str,
    path: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> Result<(u16, String), String> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "fixture.test");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let req = b.body(Full::new(Bytes::from(body.to_string()))).unwrap();
    // The connection takes the next request once it has finished with the last one: a request sent before that is
    // given back as "operation was canceled" (the connection was not ready), though nothing is wrong.
    send.ready().await.map_err(|e| e.to_string())?;
    let resp = send.send_request(req).await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body = resp
        .into_body()
        .collect()
        .await
        .map_err(|e| e.to_string())?
        .to_bytes();
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

fn wait_until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn last_id(p: &Proxy) -> u64 {
    p.list(0, 10_000, View::Full, |_| true, None, None)
        .last()
        .map(|e| e.id)
        .unwrap_or(0)
}

// ── Tests ───────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn decrypts_captures_redacts_and_replays() {
    let s = setup("capture", true);
    let (status, body) = s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        get(
            &mut c,
            "POST",
            "/form",
            "user=ann&code=pw-secret-9",
            &[("cookie", "sid=abc")],
        )
        .await
        .unwrap()
    });
    assert_eq!((status, body.as_str()), (200, "hello /form"));
    let id = wait_until("response recorded", || {
        let id = last_id(&s.proxy);
        (s.proxy.get(id, false, View::Full)?.summary.state == ExchangeState::Done).then_some(id)
    });
    s.proxy.add_secret("pw-secret-9");
    let full = s.proxy.get(id, true, View::Full).unwrap();
    assert_eq!(full.summary.url, "https://fixture.test/form");
    assert_eq!(full.summary.status, Some(200));
    assert!(full.summary.decrypted);
    assert_eq!(
        full.request_body.unwrap().text.unwrap(),
        "user=ann&code=pw-secret-9"
    );
    assert_eq!(full.response_body.unwrap().text.unwrap(), "hello /form");
    let agent = s.proxy.get(id, true, View::Agent).unwrap();
    assert_eq!(
        agent.request_body.unwrap().text.unwrap(),
        "user=ann&code=⟦pw:secret⟧"
    );
    let cookie = agent
        .request_headers
        .iter()
        .find(|h| h.name == "cookie")
        .unwrap();
    assert_eq!(cookie.value, "sid=⟦pw:cookie:fixture.test:sid⟧");
    let set_cookie = agent
        .response_headers
        .iter()
        .find(|h| h.name == "set-cookie")
        .unwrap();
    assert_eq!(set_cookie.value, "sid=⟦pw:cookie:fixture.test:sid⟧");

    // Replay: same request (with the real cookie), then a changed one.
    let again = s
        .proxy
        .replay(id, None, Some("a1".into()), Duration::from_secs(5))
        .unwrap();
    let changed = s
        .proxy
        .replay(
            id,
            Some(Modification {
                set_headers: vec![Header::new("x-test", "replayed")],
                body: Some("user=bob".into()),
                ..Default::default()
            }),
            None,
            Duration::from_secs(5),
        )
        .unwrap();
    let seen = s.fx.seen.lock().unwrap().clone();
    assert_eq!(
        seen.iter()
            .filter(|l| l.as_str() == "POST /form body=user=ann&code=pw-secret-9")
            .count(),
        2,
        "{seen:?}"
    );
    assert!(
        seen.contains(&"POST /form x-test=replayed body=user=bob".to_string()),
        "{seen:?}"
    );
    let r = s.proxy.get(again, true, View::Full).unwrap();
    assert_eq!(r.replay_of, Some(id));
    assert_eq!(r.response_body.unwrap().text.unwrap(), "hello /form");
    assert_eq!(
        s.proxy
            .get(changed, false, View::Full)
            .unwrap()
            .summary
            .status,
        Some(200)
    );
    let events = s.hooks.events.lock().unwrap().clone();
    assert!(events.contains(&("net.request".into(), id, None)));
    assert!(events.contains(&("net.response".into(), id, None)));
}

#[test]
fn agents_see_placeholders_that_resolve_only_in_their_own_slot() {
    let s = setup("placeholders", true);
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        get(
            &mut c,
            "GET",
            "/mine/api?access_token=PW_CANARY_query_1&page=1",
            "",
            &[
                ("cookie", "sid=PW_CANARY_cookie_1"),
                ("authorization", "Bearer PW_CANARY_bearer_1"),
            ],
        )
        .await
        .unwrap();
    });
    let id = wait_until("response recorded", || {
        let id = last_id(&s.proxy);
        (s.proxy.get(id, false, View::Full)?.summary.state == ExchangeState::Done).then_some(id)
    });

    // Nothing an agent gets carries a value: the exchange, the list, the events.
    let agent = s.proxy.get(id, true, View::Agent).unwrap();
    let shown = serde_json::to_string(&agent).unwrap();
    assert!(!shown.contains("PW_CANARY"), "{shown}");
    assert!(!shown.contains("secret-session"), "{shown}");
    assert_eq!(
        agent.summary.url,
        "https://fixture.test/mine/api?access_token=⟦pw:query:https://fixture.test:access_token⟧&page=1"
    );
    let auth = agent
        .request_headers
        .iter()
        .find(|h| h.name == "authorization")
        .unwrap();
    assert_eq!(auth.value, "⟦pw:header:https://fixture.test:authorization⟧");
    let listed =
        serde_json::to_string(&s.proxy.list(0, 100, View::Agent, |_| true, None, None)).unwrap();
    assert!(!listed.contains("PW_CANARY"), "{listed}");
    let events = s.hooks.urls.lock().unwrap().clone();
    assert!(
        !events.is_empty() && events.iter().all(|u| !u.contains("PW_CANARY")),
        "{events:?}"
    );
    // The user's view is unchanged.
    assert!(
        s.proxy
            .get(id, false, View::Full)
            .unwrap()
            .summary
            .url
            .contains("PW_CANARY_query_1")
    );

    // In its own slot, to its own origin, for the agent whose page made it: the live value goes out.
    let a1 = |a: &Attribution| a.owner.as_deref() == Some("a1");
    let m = Modification {
        url: Some(
            "/mine/api?access_token=⟦pw:query:https://fixture.test:access_token⟧&page=2".into(),
        ),
        set_headers: vec![Header::new(
            "Authorization",
            "⟦pw:header:https://fixture.test:authorization⟧",
        )],
        ..Default::default()
    };
    let resolved = s.proxy.resolve_placeholders(id, &m, a1).unwrap();
    let again = s
        .proxy
        .replay(
            id,
            Some(resolved),
            Some("a1".into()),
            Duration::from_secs(5),
        )
        .unwrap();
    let seen = s.fx.seen.lock().unwrap().clone();
    assert_eq!(
        seen.iter()
            .filter(|l| l.as_str() == "auth /mine/api Bearer PW_CANARY_bearer_1")
            .count(),
        2,
        "{seen:?}"
    );
    let replayed = s.proxy.get(again, true, View::Agent).unwrap();
    assert!(
        replayed.summary.url.ends_with("&page=2"),
        "{}",
        replayed.summary.url
    );
    assert!(
        !serde_json::to_string(&replayed)
            .unwrap()
            .contains("PW_CANARY")
    );

    // Anywhere else it is refused, and nothing is sent.
    let refused = |m: Modification| s.proxy.resolve_placeholders(id, &m, a1).unwrap_err();
    refused(Modification {
        set_headers: vec![Header::new(
            "x-test",
            "⟦pw:header:https://fixture.test:authorization⟧",
        )],
        ..Default::default()
    });
    refused(Modification {
        body: Some("leak=⟦pw:cookie:fixture.test:sid⟧".into()),
        ..Default::default()
    });
    refused(Modification {
        url: Some("/mine/api?next=⟦pw:cookie:fixture.test:sid⟧".into()),
        ..Default::default()
    });
    assert!(
        s.proxy
            .resolve_placeholders(id, &m, |a| a.owner.as_deref() == Some("b2"))
            .is_err(),
        "an agent that never saw the exchange"
    );
    assert_eq!(seen.len(), s.fx.seen.lock().unwrap().len());
}

#[test]
fn send_makes_new_requests_with_placeholders_resolved() {
    let s = setup("send", true);
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        get(
            &mut c,
            "GET",
            "/mine/first",
            "",
            &[("authorization", "Bearer PW_CANARY_send_1")],
        )
        .await
        .unwrap();
    });
    wait_until("first recorded", || {
        let id = last_id(&s.proxy);
        (s.proxy.get(id, false, View::Full)?.summary.state == ExchangeState::Done).then_some(id)
    });
    let a1 = |a: &Attribution| a.owner.as_deref() == Some("a1");
    let auth = Header::new(
        "Authorization",
        "⟦pw:header:https://fixture.test:authorization⟧",
    );
    let id = s
        .proxy
        .send(
            "get",
            "https://fixture.test/mine/next?page=2",
            std::slice::from_ref(&auth),
            None,
            Some("a1".into()),
            a1,
            Duration::from_secs(5),
        )
        .unwrap();
    let e = s.proxy.get(id, true, View::Agent).unwrap();
    assert_eq!(e.summary.status, Some(200));
    assert!(!serde_json::to_string(&e).unwrap().contains("PW_CANARY"));
    assert_eq!(e.response_body.unwrap().text.unwrap(), "hello /mine/next");
    let seen = s.fx.seen.lock().unwrap().clone();
    assert!(
        seen.contains(&"auth /mine/next Bearer PW_CANARY_send_1".to_string()),
        "{seen:?}"
    );
    // Another site, or not http(s): nothing is sent.
    let before = s.fx.seen.lock().unwrap().len();
    let other = s.proxy.send(
        "GET",
        "https://elsewhere.test/x",
        std::slice::from_ref(&auth),
        None,
        Some("a1".into()),
        a1,
        Duration::from_secs(5),
    );
    assert!(
        matches!(other, Err(pw_net::SendError::Forbidden(_))),
        "{other:?}"
    );
    let file = s.proxy.send(
        "GET",
        "file:///etc/hosts",
        &[],
        None,
        Some("a1".into()),
        a1,
        Duration::from_secs(5),
    );
    assert!(
        matches!(file, Err(pw_net::SendError::Invalid(_))),
        "{file:?}"
    );
    assert_eq!(s.fx.seen.lock().unwrap().len(), before);
}

#[test]
fn engine_reported_exchanges_are_masked_and_feed_the_vault() {
    let s = setup("engine", true);
    let who = Attribution {
        page: Some(PageId("p1.1".into())),
        owner: Some("a1".into()),
        action: None,
    };
    let id = s.proxy.record_engine(
        pw_net::EngineExchange {
            method: "GET".into(),
            url: "https://fixture.test/mine/feed".into(),
            request_headers: vec![Header::new("Authorization", "Bearer PW_CANARY_engine_1")],
            status: Some(200),
            response_headers: vec![
                Header::new("Content-Type", "application/json"),
                Header::new("Content-Encoding", "br"),
            ],
            response_body: Some(br#"{"items":[{"text":"hello"}]}"#.to_vec()),
            ..Default::default()
        },
        who.clone(),
    );
    let e = s.proxy.get(id, true, View::Agent).unwrap();
    assert_eq!(e.summary.rule.as_deref(), Some("inspector"));
    assert!(!serde_json::to_string(&e).unwrap().contains("PW_CANARY"));
    assert_eq!(
        e.response_body.unwrap().text.as_deref(),
        Some(r#"{"items":[{"text":"hello"}]}"#),
        "shown as reported, not decoded again"
    );
    // Its secret resolves in a new request to the same site.
    let a1 = |a: &Attribution| a.owner.as_deref() == Some("a1");
    let sent = s
        .proxy
        .send(
            "GET",
            "https://fixture.test/mine/again",
            &[Header::new(
                "Authorization",
                "⟦pw:header:https://fixture.test:authorization⟧",
            )],
            None,
            Some("a1".into()),
            a1,
            Duration::from_secs(5),
        )
        .unwrap();
    assert_eq!(
        s.proxy.get(sent, false, View::Full).unwrap().summary.status,
        Some(200)
    );
    assert!(
        s.fx.seen
            .lock()
            .unwrap()
            .contains(&"auth /mine/again Bearer PW_CANARY_engine_1".to_string())
    );
    // Response bodies are kept only with bodies on, as from the proxy.
    s.proxy.set_bodies(false);
    let id = s.proxy.record_engine(
        pw_net::EngineExchange {
            method: "GET".into(),
            url: "https://fixture.test/mine/feed".into(),
            status: Some(200),
            response_body: Some(br#"{"items":[]}"#.to_vec()),
            ..Default::default()
        },
        who,
    );
    assert!(
        s.proxy
            .get(id, true, View::Agent)
            .unwrap()
            .response_body
            .is_none()
    );
}

#[test]
fn bodies_are_capped_and_optional() {
    let s = setup("bodies", true);
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        assert_eq!(
            get(&mut c, "GET", "/big", "", &[]).await.unwrap().1.len(),
            100_000
        );
    });
    let id = wait_until("big", || {
        let id = last_id(&s.proxy);
        (s.proxy.get(id, false, View::Full)?.summary.state == ExchangeState::Done).then_some(id)
    });
    let b = s
        .proxy
        .get(id, true, View::Full)
        .unwrap()
        .response_body
        .unwrap();
    assert_eq!(b.size, 100_000);
    assert!(!b.truncated, "1 MiB limit by default");
    s.proxy.set_bodies(false);
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        get(&mut c, "GET", "/small", "", &[]).await.unwrap();
    });
    let id = wait_until("small", || {
        let id = last_id(&s.proxy);
        (s.proxy.get(id, false, View::Full)?.summary.state == ExchangeState::Done).then_some(id)
    });
    let e = s.proxy.get(id, true, View::Full).unwrap();
    assert!(e.response_body.is_none());
    assert_eq!(e.summary.size, Some("hello /small".len() as u64));
}

#[test]
fn rules_mock_drop_modify_and_apply_only_to_their_owners_pages() {
    let s = setup("rules", true);
    let rule = |url: &str, action| Rule {
        url: Some(url.into()),
        method: None,
        action,
    };
    s.proxy.add_rule(
        rule(
            "*/mine/mock",
            RuleAction::Fulfill(Mock {
                status: 418,
                body: Some("mocked".into()),
                ..Default::default()
            }),
        ),
        Some("a1".into()),
        false,
    );
    s.proxy.add_rule(
        rule("*/mine/drop", RuleAction::Drop),
        Some("a1".into()),
        false,
    );
    s.proxy.add_rule(
        rule(
            "*/mine/modify",
            RuleAction::Modify(Modification {
                set_headers: vec![Header::new("x-test", "1")],
                ..Default::default()
            }),
        ),
        Some("a1".into()),
        false,
    );
    // Someone else's page (not attributed to a1): a1's rule doesn't touch it.
    s.proxy.add_rule(
        rule("*/other/mock", RuleAction::Drop),
        Some("a1".into()),
        false,
    );
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        assert_eq!(
            get(&mut c, "GET", "/mine/mock", "", &[]).await.unwrap(),
            (418, "mocked".to_string())
        );
        assert_eq!(
            get(&mut c, "GET", "/mine/modify", "", &[]).await.unwrap().0,
            200
        );
        assert_eq!(
            get(&mut c, "GET", "/other/mock", "", &[]).await.unwrap().0,
            200
        );
        let mut c = h1(&s.proxy).await;
        assert!(
            get(&mut c, "GET", "/mine/drop", "", &[]).await.is_err(),
            "dropped like a network failure"
        );
    });
    let seen = s.fx.seen.lock().unwrap().clone();
    assert!(
        !seen
            .iter()
            .any(|l| l.contains("/mine/mock") || l.contains("/mine/drop")),
        "{seen:?}"
    );
    assert!(
        seen.contains(&"GET /mine/modify x-test=1".to_string()),
        "{seen:?}"
    );
    assert!(seen.contains(&"GET /other/mock".to_string()));
    let list = s.proxy.list(
        0,
        100,
        View::Full,
        |a| a.owner.as_deref() == Some("a1"),
        None,
        None,
    );
    let rules: Vec<_> = list
        .iter()
        .map(|e| {
            (
                e.url.rsplit('/').next().unwrap().to_string(),
                e.rule.clone(),
            )
        })
        .collect();
    assert!(
        rules.contains(&("mock".into(), Some("fulfilled".into()))),
        "{rules:?}"
    );
    assert!(rules.contains(&("drop".into(), Some("dropped".into()))));
    assert!(rules.contains(&("modify".into(), Some("modified".into()))));
    assert!(list.iter().all(|e| e.page == Some(PageId("p1.1".into()))));
}

#[test]
fn held_requests_wait_for_a_decision_or_the_timeout() {
    let s = setup("hold", true);
    s.proxy.add_rule(
        Rule {
            url: Some("*/held*".into()),
            method: Some("POST".into()),
            action: RuleAction::Hold,
        },
        None,
        true,
    );
    let send = |path: &'static str| {
        let port = s.proxy.port();
        let ca = s.proxy.ca_der();
        s.rt.spawn(async move {
            let tls = connect(port, &[ca], &[b"http/1.1"]).await.unwrap();
            let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
                .await
                .unwrap();
            tokio::spawn(conn);
            get(&mut send, "POST", path, "original", &[]).await
        })
    };
    let first = send("/held/1");
    let id = wait_until("held", || {
        s.proxy
            .list(
                0,
                100,
                View::Full,
                |_| true,
                None,
                Some(ExchangeState::Held),
            )
            .first()
            .map(|e| e.id)
    });
    assert!(s.fx.seen.lock().unwrap().is_empty(), "not sent while held");
    assert!(s.proxy.resolve(
        id,
        Decision::Continue(Modification {
            body: Some("changed".into()),
            url: Some("/held/2".into()),
            ..Default::default()
        })
    ));
    assert_eq!(
        s.rt.block_on(first).unwrap().unwrap(),
        (200, "hello /held/2".to_string())
    );
    assert!(
        s.fx.seen
            .lock()
            .unwrap()
            .contains(&"POST /held/2 body=changed".to_string())
    );
    let e = s.proxy.get(id, true, View::Full).unwrap();
    assert_eq!(
        e.summary.url, "https://fixture.test/held/2",
        "records the request as sent"
    );
    assert_eq!(e.summary.rule.as_deref(), Some("held"));

    let second = send("/held/3");
    let id = wait_until("held again", || {
        s.proxy
            .list(
                0,
                100,
                View::Full,
                |_| true,
                None,
                Some(ExchangeState::Held),
            )
            .first()
            .map(|e| e.id)
    });
    assert!(s.proxy.resolve(
        id,
        Decision::Fulfill(Mock {
            status: 202,
            body: Some("answered".into()),
            ..Default::default()
        })
    ));
    assert_eq!(
        s.rt.block_on(second).unwrap().unwrap(),
        (202, "answered".to_string())
    );

    // Nobody answers: it goes on unchanged after the hold timeout (1.5 s here).
    let started = Instant::now();
    let third = send("/held/4");
    assert_eq!(
        s.rt.block_on(third).unwrap().unwrap(),
        (200, "hello /held/4".to_string())
    );
    assert!(started.elapsed() >= Duration::from_millis(1400));
    assert!(
        s.hooks
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(k, _, _)| k == "net.held")
    );
}

#[test]
fn without_decryption_tunnels_pass_through_and_are_recorded() {
    let s = setup("tunnel", true);
    s.proxy.set_decrypt(false);
    let r = s.rt.block_on(async {
        // The client now sees the real server's certificate.
        assert!(
            connect(s.proxy.port(), &[s.proxy.ca_der()], &[b"http/1.1"])
                .await
                .is_err()
        );
        let tls = connect(
            s.proxy.port(),
            std::slice::from_ref(&s.fx.ca),
            &[b"http/1.1"],
        )
        .await
        .unwrap();
        let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .unwrap();
        tokio::spawn(conn);
        let r = get(&mut send, "GET", "/through", "", &[]).await.unwrap();
        drop(send);
        r
    });
    assert_eq!(r, (200, "hello /through".to_string()));
    let tunnel = wait_until("tunnel closed", || {
        s.proxy
            .list(
                0,
                100,
                View::Full,
                |_| true,
                None,
                Some(ExchangeState::Done),
            )
            .into_iter()
            .find(|e| e.method == "CONNECT")
    });
    assert_eq!(tunnel.url, "fixture.test:443");
    assert!(!tunnel.decrypted);
    assert!(
        tunnel.size.unwrap() > 100,
        "bytes received through the tunnel"
    );
}

#[test]
fn untrusted_upstream_is_refused() {
    let s = setup("untrusted", false);
    // The page's own handshake fails (the tunnel closes), as it would talking to that server directly.
    let r =
        s.rt.block_on(connect(s.proxy.port(), &[s.proxy.ca_der()], &[b"http/1.1"]));
    assert!(r.is_err());
    let e = s.proxy.get(last_id(&s.proxy), false, View::Full).unwrap();
    assert_eq!(e.summary.method, "CONNECT");
    assert_eq!(e.summary.state, ExchangeState::Failed);
    assert!(
        e.error
            .as_deref()
            .unwrap()
            .contains("TLS with fixture.test"),
        "{e:?}"
    );
    assert!(s.fx.seen.lock().unwrap().is_empty());
}

#[test]
fn hosts_whose_pages_refuse_the_session_certificate_are_tunnelled() {
    let s = setup("refused", true);
    // A page that trusts only the real server's CA (as WebKit does on HSTS preload hosts) refuses the session's
    // certificate; from then on that host is tunnelled, so its retry reaches the real server.
    let first = s.rt.block_on(connect(
        s.proxy.port(),
        std::slice::from_ref(&s.fx.ca),
        &[b"http/1.1"],
    ));
    assert!(first.is_err(), "the session certificate is refused");
    assert_eq!(
        wait_until("refusal noted", || {
            let u = s.proxy.undecryptable();
            (!u.is_empty()).then_some(u)
        }),
        vec!["fixture.test".to_string()]
    );
    let again = s.rt.block_on(connect(
        s.proxy.port(),
        std::slice::from_ref(&s.fx.ca),
        &[b"http/1.1"],
    ));
    assert!(again.is_ok(), "{again:?}");
    // Pages that trust the session CA elsewhere are unaffected.
    assert!(s.proxy.decrypt());
}

#[test]
fn turning_decryption_on_closes_open_tunnels() {
    let s = setup("tunnel-then-decrypt", true);
    s.proxy.set_decrypt(false);
    // A page's connection opened while decryption was off: a tunnel to the real server.
    let tunnel =
        s.rt.block_on(connect(
            s.proxy.port(),
            std::slice::from_ref(&s.fx.ca),
            &[b"http/1.1"],
        ))
        .unwrap();
    s.proxy.set_decrypt(true);
    // The tunnel is closed, so the engine reconnects; the new connection is decrypted.
    let closed = s.rt.block_on(async {
        let mut tls = tunnel;
        let mut buf = [0u8; 16];
        tokio::time::timeout(Duration::from_secs(5), tls.read(&mut buf))
            .await
            .map(|r| matches!(r, Ok(0) | Err(_)))
    });
    assert_eq!(closed, Ok(true), "the tunnel closes");
    let tunnels = s.proxy.list(0, 100, View::Full, |_| true, None, None);
    let t = tunnels.iter().find(|e| e.method == "CONNECT").unwrap();
    assert_eq!(t.state, ExchangeState::Failed);
    let (status, _) = s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        get(&mut c, "GET", "/after", "", &[]).await.unwrap()
    });
    assert_eq!(status, 200);
    let id = wait_until("decrypted request", || {
        let id = last_id(&s.proxy);
        let e = s.proxy.get(id, false, View::Full)?;
        (e.summary.url == "https://fixture.test/after").then_some(id)
    });
    assert!(
        s.proxy
            .get(id, false, View::Full)
            .unwrap()
            .summary
            .decrypted
    );
}

#[test]
fn unreachable_servers_fail_the_connect() {
    let s = setup("unreachable", true);
    let reply = s.rt.block_on(async {
        let mut tcp = TcpStream::connect(("127.0.0.1", s.proxy.port()))
            .await
            .unwrap();
        tcp.write_all(b"CONNECT nowhere.invalid:443 HTTP/1.1\r\nHost: nowhere.invalid:443\r\n\r\n")
            .await
            .unwrap();
        let mut buf = vec![0u8; 512];
        let n = tcp.read(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    assert!(reply.starts_with("HTTP/1.1 502"), "{reply}");
    let e = s.proxy.get(last_id(&s.proxy), false, View::Full).unwrap();
    assert_eq!(
        (e.summary.method.as_str(), e.summary.state),
        ("CONNECT", ExchangeState::Failed)
    );
}

#[test]
fn websockets_are_relayed_and_counted() {
    let s = setup("ws", true);
    let echoed = s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        let req = Request::builder()
            .uri("/ws")
            .header("host", "fixture.test")
            .header("upgrade", "websocket")
            .header("connection", "upgrade")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let mut resp = c.send_request(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
        assert_eq!(
            resp.headers()["sec-websocket-accept"],
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        let mut io = TokioIo::new(hyper::upgrade::on(&mut resp).await.unwrap());
        let payload = b"ping";
        let mask = [1u8, 2, 3, 4];
        let mut frame = vec![0x81, 0x80 | payload.len() as u8];
        frame.extend(mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        io.write_all(&frame).await.unwrap();
        let mut back = Vec::new();
        io.read_to_end(&mut back).await.unwrap();
        back
    });
    assert_eq!(&echoed[2..6], b"ping");
    let ws = wait_until("ws closed", || {
        let e = s.proxy.get(last_id(&s.proxy), false, View::Full)?;
        e.ws.filter(|w| !w.open)
    });
    assert_eq!((ws.sent_frames, ws.received_frames), (1, 2), "{ws:?}");
    let kinds: Vec<_> = s
        .hooks
        .events
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.0.clone())
        .collect();
    assert_eq!(
        kinds.iter().filter(|k| *k == "net.ws").count(),
        2,
        "open and close: {kinds:?}"
    );
}

#[test]
fn plain_http_in_absolute_form_and_inside_tunnels() {
    let s = setup("plain", true);
    s.rt.block_on(async {
        // Absolute form (libsoup on Linux).
        let tcp = TcpStream::connect(("127.0.0.1", s.proxy.port()))
            .await
            .unwrap();
        let (mut send, conn) =
            hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(tcp))
                .await
                .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .uri("http://fixture.test/absolute")
            .header("host", "fixture.test")
            .body(Empty::new())
            .unwrap();
        let resp = send.send_request(req).await.unwrap();
        assert_eq!(
            resp.into_body().collect().await.unwrap().to_bytes(),
            "hello /absolute"
        );
        // CONNECT to port 80 with plain HTTP inside (WebKit on macOS), while decryption is off: still visible.
        let mut tcp = TcpStream::connect(("127.0.0.1", s.proxy.port()))
            .await
            .unwrap();
        tcp.write_all(b"CONNECT fixture.test:80 HTTP/1.1\r\nHost: fixture.test:80\r\n\r\n")
            .await
            .unwrap();
        let mut buf = [0u8; 256];
        let n = tcp.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"HTTP/1.1 200"));
        let (mut send, conn) =
            hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(tcp))
                .await
                .unwrap();
        tokio::spawn(conn);
        let req = Request::builder()
            .uri("/tunnelled")
            .header("host", "fixture.test")
            .body(Empty::new())
            .unwrap();
        let resp = send.send_request(req).await.unwrap();
        assert_eq!(
            resp.into_body().collect().await.unwrap().to_bytes(),
            "hello /tunnelled"
        );
    });
    let urls: Vec<_> = s
        .proxy
        .list(0, 100, View::Full, |_| true, None, None)
        .into_iter()
        .map(|e| e.url)
        .collect();
    assert_eq!(
        urls,
        vec![
            "http://fixture.test/absolute",
            "http://fixture.test/tunnelled"
        ]
    );
}

#[test]
fn http2_from_the_page_side() {
    let s = setup("h2", true);
    let bodies = s.rt.block_on(async {
        let tls = connect(s.proxy.port(), &[s.proxy.ca_der()], &[b"h2", b"http/1.1"])
            .await
            .unwrap();
        assert_eq!(tls.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
        let (send, conn) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
                .await
                .unwrap();
        tokio::spawn(conn);
        // Concurrent streams on one connection.
        let mut tasks = vec![];
        for i in 0..5 {
            let mut send = send.clone();
            tasks.push(tokio::spawn(async move {
                let req = Request::builder()
                    .uri(format!("https://fixture.test/h2/{i}"))
                    .body(Full::new(Bytes::new()))
                    .unwrap();
                let resp = send.send_request(req).await.unwrap();
                resp.into_body().collect().await.unwrap().to_bytes()
            }));
        }
        let mut out = vec![];
        for t in tasks {
            out.push(t.await.unwrap());
        }
        out
    });
    for (i, b) in bodies.iter().enumerate() {
        assert_eq!(b, &format!("hello /h2/{i}"));
    }
    assert_eq!(s.fx.seen.lock().unwrap().len(), 5);
}

#[test]
fn turning_decryption_off_closes_decrypted_connections() {
    let s = setup("switch-off", true);
    s.rt.block_on(async {
        let mut c = h1(&s.proxy).await;
        assert_eq!(get(&mut c, "GET", "/one", "", &[]).await.unwrap().0, 200);
        s.proxy.set_decrypt(false);
        // The kept-alive decrypted connection is closed; the next request on it fails instead of being decrypted.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(get(&mut c, "GET", "/two", "", &[]).await.is_err());
    });
    assert!(!s.fx.seen.lock().unwrap().iter().any(|l| l.contains("/two")));
}

#[test]
fn staged_responses_answer_once_and_decrypt_their_host() {
    let s = setup("staged", true);
    s.proxy.set_decrypt(false);
    s.proxy.stage(
        "https://fixture.test/.well-known/purowser-cookies/t1",
        Mock {
            status: 204,
            headers: vec![Header::new("set-cookie", "sid=1; Path=/; HttpOnly; Secure")],
            ..Default::default()
        },
    );
    let (first, second) = s.rt.block_on(async {
        // Decrypted for this host although decryption is off: the client trusts only the session CA.
        let mut c = h1(&s.proxy).await;
        let req = Request::builder()
            .uri("/.well-known/purowser-cookies/t1")
            .header("host", "fixture.test")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = c.send_request(req).await.unwrap();
        let first = (
            resp.status().as_u16(),
            resp.headers().get("set-cookie").cloned(),
        );
        let second = get(&mut c, "GET", "/.well-known/purowser-cookies/t1", "", &[])
            .await
            .unwrap()
            .0;
        (first, second)
    });
    assert_eq!(first.0, 204);
    assert_eq!(first.1.unwrap(), "sid=1; Path=/; HttpOnly; Secure");
    assert_eq!(second, 200, "one shot: the next one goes to the server");
    assert_eq!(s.fx.seen.lock().unwrap().len(), 1);
}

/// A server that closes every connection after one response (`Connection: close`), behind a plain tunnel the page
/// keeps using: every request on the tunnel still gets through.
#[test]
fn tunnels_outlive_upstreams_that_close_after_each_response() {
    use std::io::{BufRead, Write};
    let closing = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closing.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in closing.incoming().flatten() {
            let mut r = std::io::BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
            }
            let path = line.split(' ').nth(1).unwrap_or("").to_string();
            let body = format!("hello {path}");
            let mut s = s;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = std::env::temp_dir().join(format!("pw-net-closing-{}", std::process::id()));
    let mut config = Config::new(&dir);
    config.host_overrides = HashMap::from([(
        format!("closing.test:{port}"),
        SocketAddr::from(([127, 0, 0, 1], port)),
    )]);
    let proxy = Proxy::start(config, Arc::new(TestHooks::default())).unwrap();
    let bodies = rt.block_on(async {
        let mut tcp = TcpStream::connect(("127.0.0.1", proxy.port()))
            .await
            .unwrap();
        tcp.write_all(
            format!("CONNECT closing.test:{port} HTTP/1.1\r\nHost: closing.test:{port}\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
        let mut buf = [0u8; 256];
        let n = tcp.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"HTTP/1.1 200"));
        let (mut send, conn) =
            hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(tcp))
                .await
                .unwrap();
        tokio::spawn(conn);
        let mut out = vec![];
        for p in ["/one", "/two", "/three"] {
            // The connection takes the next request once it has finished with the last one.
            tokio::time::timeout(Duration::from_secs(5), send.ready())
                .await
                .unwrap_or_else(|_| panic!("{p}: the kept tunnel never got ready"))
                .unwrap();
            let req = Request::builder()
                .uri(p)
                .header("host", "closing.test")
                .body(Empty::new())
                .unwrap();
            let resp = tokio::time::timeout(Duration::from_secs(5), send.send_request(req))
                .await
                .unwrap_or_else(|_| panic!("{p}: no answer on the kept tunnel"))
                .unwrap();
            out.push(resp.into_body().collect().await.unwrap().to_bytes());
        }
        out
    });
    assert_eq!(bodies, vec!["hello /one", "hello /two", "hello /three"]);
    let _ = std::fs::remove_dir_all(&dir);
}

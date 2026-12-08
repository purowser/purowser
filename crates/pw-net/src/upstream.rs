//! Connections to the real servers. Their certificates are checked here, with the platform's verifier (the user's
//! trust settings apply), because the page only ever sees the session CA's leaves.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::Uri;
use http_body_util::combinators::BoxBody;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub(crate) type ReqBody = BoxBody<Bytes, BoxError>;
pub(crate) type HttpClient = Client<Connector, ReqBody>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Where to connect: `host:port` overrides (tests: a made-up host only the proxy resolves), else the system resolver.
pub(crate) async fn resolve(
    overrides: &HashMap<String, SocketAddr>,
    host: &str,
    port: u16,
) -> std::io::Result<Vec<SocketAddr>> {
    if let Some(a) = overrides.get(&format!("{host}:{port}")) {
        return Ok(vec![*a]);
    }
    Ok(tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::NotFound, NoName(e)))?
        .collect())
}

/// The resolver's error for a name it couldn't resolve, marked so (`unreachable`).
#[derive(Debug)]
struct NoName(std::io::Error);

impl std::fmt::Display for NoName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for NoName {}

/// Why a connection to a site couldn't be made, from `connect_tcp`'s error.
pub(crate) fn unreachable(e: &std::io::Error) -> crate::Unreachable {
    use std::io::ErrorKind;
    if e.get_ref().is_some_and(|inner| inner.is::<NoName>()) {
        return crate::Unreachable::Name;
    }
    match e.kind() {
        ErrorKind::ConnectionRefused => crate::Unreachable::Refused,
        ErrorKind::TimedOut => crate::Unreachable::TimedOut,
        _ => crate::Unreachable::Other,
    }
}

pub(crate) async fn connect_tcp(
    overrides: &HashMap<String, SocketAddr>,
    host: &str,
    port: u16,
) -> std::io::Result<TcpStream> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let addrs = resolve(overrides, host, port).await?;
    connect_any(host, addrs).await
}

/// A host's addresses tried as a browser tries them (Happy Eyeballs): the first at once, the next when the one before
/// hasn't connected within `NEXT_ATTEMPT` (or failed), the address families taking turns; the first to connect wins
/// and the others are dropped. One after another with a long timeout each, a path that swallows packets (a broken
/// IPv6 route) held a page for that timeout where a browser on its own moves on in a quarter of a second.
async fn connect_any(host: &str, addrs: Vec<SocketAddr>) -> std::io::Result<TcpStream> {
    let mut waiting = interleaved(addrs).into_iter();
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, format!("{host}: no address"));
    let mut attempts = tokio::task::JoinSet::new();
    let start = |attempts: &mut tokio::task::JoinSet<_>, a: SocketAddr| {
        attempts.spawn(async move {
            tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(a)).await
        });
    };
    match waiting.next() {
        Some(a) => start(&mut attempts, a),
        None => return Err(last),
    }
    loop {
        let more = !waiting.as_slice().is_empty();
        tokio::select! {
            done = attempts.join_next() => {
                match done {
                    Some(Ok(Ok(Ok(s)))) => {
                        let _ = s.set_nodelay(true);
                        return Ok(s);
                    }
                    Some(Ok(Ok(Err(e)))) => last = e,
                    Some(Ok(Err(_))) => {
                        last = std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            format!("{host}: connect timed out"),
                        )
                    }
                    Some(Err(e)) => last = std::io::Error::other(e.to_string()),
                    None => return Err(last),
                }
                // A failure starts the next address at once.
                match waiting.next() {
                    Some(a) => start(&mut attempts, a),
                    None if attempts.is_empty() => return Err(last),
                    None => {}
                }
            }
            _ = tokio::time::sleep(NEXT_ATTEMPT), if more => {
                if let Some(a) = waiting.next() {
                    start(&mut attempts, a);
                }
            }
        }
    }
}

/// How long an attempt has before the next address is tried beside it (RFC 8305's recommended delay).
const NEXT_ATTEMPT: Duration = Duration::from_millis(250);

/// The resolver's order, with the two address families taking turns from the first one's.
fn interleaved(addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let first_v6 = addrs.first().is_some_and(SocketAddr::is_ipv6);
    let (mut same, mut other): (std::collections::VecDeque<_>, std::collections::VecDeque<_>) =
        addrs.into_iter().partition(|a| a.is_ipv6() == first_v6);
    let mut out = Vec::with_capacity(same.len() + other.len());
    while !same.is_empty() || !other.is_empty() {
        out.extend(same.pop_front());
        out.extend(other.pop_front());
    }
    out
}

/// The platform's verifier; with `extra_roots` (tests), certificates chaining to those are accepted too.
pub(crate) fn tls_config(extra_roots: &[Vec<u8>]) -> Result<Arc<ClientConfig>, String> {
    let provider = crate::provider();
    let platform = Arc::new(
        rustls_platform_verifier::Verifier::new(provider.clone()).map_err(|e| e.to_string())?,
    );
    let verifier: Arc<dyn ServerCertVerifier> = if extra_roots.is_empty() {
        platform
    } else {
        let mut roots = RootCertStore::empty();
        for r in extra_roots {
            roots
                .add(CertificateDer::from(r.clone()))
                .map_err(|e| e.to_string())?;
        }
        let extra = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .map_err(|e| e.to_string())?;
        Arc::new(Either { extra, platform })
    };
    let mut c = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

#[derive(Debug)]
struct Either {
    extra: Arc<WebPkiServerVerifier>,
    platform: Arc<rustls_platform_verifier::Verifier>,
}

impl ServerCertVerifier for Either {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.extra
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            .or_else(|_| {
                self.platform
                    .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.platform.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.platform.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.platform.supported_verify_schemes()
    }
}

/// hyper's pooled client, connecting through [`Connector`].
pub(crate) fn client(connector: Connector) -> HttpClient {
    Client::builder(TokioExecutor::new())
        .pool_idle_timeout(Duration::from_secs(60))
        .build(connector)
}

#[derive(Clone)]
pub(crate) struct Connector {
    pub overrides: Arc<HashMap<String, SocketAddr>>,
    pub tls: Arc<ClientConfig>,
}

impl tower_service::Service<Uri> for Connector {
    type Response = Upstream;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Upstream, BoxError>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            let https = uri.scheme_str() == Some("https");
            let host = uri.host().ok_or("no host in URL")?.to_string();
            let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
            let tcp = connect_tcp(&this.overrides, &host, port).await?;
            if !https {
                return Ok(Upstream {
                    io: TokioIo::new(Io::Plain(tcp)),
                    h2: false,
                });
            }
            let name = ServerName::try_from(
                host.trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_string(),
            )?;
            let tls = TlsConnector::from(this.tls.clone())
                .connect(name, tcp)
                .await
                .map_err(|e| format!("TLS with {host}: {e}"))?;
            let h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
            Ok(Upstream {
                io: TokioIo::new(Io::Tls(Box::new(tls))),
                h2,
            })
        })
    }
}

pub(crate) enum Io {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Io::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Io::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_flush(cx),
            Io::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Io::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Io::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

pub(crate) struct Upstream {
    io: TokioIo<Io>,
    h2: bool,
}

impl Connection for Upstream {
    fn connected(&self) -> Connected {
        let c = Connected::new();
        if self.h2 { c.negotiated_h2() } else { c }
    }
}

impl hyper::rt::Read for Upstream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_read(cx, buf)
    }
}

impl hyper::rt::Write for Upstream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write(cx, buf)
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    /// An address of the documentation range: nothing answers it, a connection there waits out its timeout.
    fn swallowed() -> SocketAddr {
        "192.0.2.1:9".parse().unwrap()
    }

    #[test]
    fn the_families_take_turns_from_the_first() {
        let a = |s: &str| s.parse::<SocketAddr>().unwrap();
        let got = interleaved(vec![
            a("[::1]:1"),
            a("[::2]:1"),
            a("10.0.0.1:1"),
            a("[::3]:1"),
            a("10.0.0.2:1"),
        ]);
        assert_eq!(
            got,
            vec![
                a("[::1]:1"),
                a("10.0.0.1:1"),
                a("[::2]:1"),
                a("10.0.0.2:1"),
                a("[::3]:1")
            ]
        );
        assert!(interleaved(vec![]).is_empty());
    }

    /// An address that swallows the connection holds the next one back for a quarter of a second, not its timeout.
    #[tokio::test]
    async fn a_silent_address_holds_the_next_back_only_briefly() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap();
        let started = std::time::Instant::now();
        let s = connect_any("example.test", vec![swallowed(), open])
            .await
            .unwrap();
        assert_eq!(s.peer_addr().unwrap(), open);
        // Not the silent one's timeout (a network that refuses the documentation range at once is quicker still).
        let took = started.elapsed();
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    /// A refused address goes on to the next at once; the first address that answers is the one used.
    #[tokio::test]
    async fn a_refused_address_goes_on_at_once() {
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap();
        let started = std::time::Instant::now();
        let s = connect_any("example.test", vec![closed, open])
            .await
            .unwrap();
        assert_eq!(s.peer_addr().unwrap(), open);
        assert!(started.elapsed() < NEXT_ATTEMPT, "{:?}", started.elapsed());
        let e = connect_any("example.test", vec![closed]).await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused);
        let e = connect_any("example.test", vec![]).await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    }
}

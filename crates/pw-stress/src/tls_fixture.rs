//! An HTTPS fixture for network-capture tests: its own CA (written to a file the app's proxy is told to trust
//! upstream), a certificate for `fixture.test`, and a page that fetches a subresource, registers a service worker and
//! fetches through it (the worker then fetches from the network itself).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

const PAGE: &str = "<!doctype html><title>start</title><h1>TLS</h1><script>(async () => {\
  const sub = await (await fetch('/sub')).text();\
  await navigator.serviceWorker.register('/sw.js'); await navigator.serviceWorker.ready;\
  if (!navigator.serviceWorker.controller)\
    await new Promise(r => navigator.serviceWorker.addEventListener('controllerchange', r));\
  const v = await (await fetch('/via-sw')).text();\
  document.title = 'done ' + sub + ' | ' + v;\
})().catch(e => document.title = 'err ' + e)</script>";

/// A page that fetches after its load: a search on a press, a sign-in that posts its form (as JSON, or form-encoded
/// with `?form`), a poll every second with `?poll`; its title says whether it came back from the back-forward cache.
const APP: &str = "<!doctype html><title>app</title><h1>App</h1>\
<input aria-label='Query' id='q'><button id='go'>Search</button><p id='found'></p>\
<form id='f'><input aria-label='Email' id='email'><input aria-label='Password' type='password' id='pw'>\
<button>Sign in</button></form><p id='signed'></p><a href='https://other.test/app'>Elsewhere</a>\
<script>\
document.getElementById('go').onclick = async () => {\
  const r = await fetch('/api/search?q=' + encodeURIComponent(document.getElementById('q').value));\
  document.getElementById('found').textContent = await r.text(); };\
document.getElementById('f').onsubmit = async (e) => { e.preventDefault();\
  const email = document.getElementById('email').value, password = document.getElementById('pw').value;\
  const form = location.search.includes('form');\
  const r = await fetch('/api/login', {method: 'POST',\
    headers: {'content-type': form ? 'application/x-www-form-urlencoded' : 'application/json'},\
    body: form ? new URLSearchParams({email, password}).toString() : JSON.stringify({email, password})});\
  document.getElementById('signed').textContent = await r.text(); };\
if (location.search.includes('poll')) setInterval(() => fetch('/api/poll'), 1000);\
addEventListener('pageshow', (e) => { document.title = 'app ' + (e.persisted ? 'restored' : 'loaded'); });\
</script>";

const SW: &str = "self.addEventListener('install', () => self.skipWaiting());\
self.addEventListener('activate', e => e.waitUntil(clients.claim()));\
self.addEventListener('fetch', e => { if (e.request.url.endsWith('/via-sw')) e.respondWith(fetch('/sw-fetched')); });";

pub struct TlsFixture {
    port: u16,
    ca_file: PathBuf,
    log: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

impl TlsFixture {
    pub fn start() -> Self {
        let mut ca_params = rcgen::CertificateParams::default();
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "TLS Fixture CA");
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let issuer = rcgen::Issuer::new(ca_params, ca_key);
        let key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec![
            "fixture.test".to_string(),
            "other.test".to_string(),
        ])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let ca_file = dir.path().join("fixture-ca.der");
        std::fs::write(&ca_file, ca.der()).unwrap();
        let config =
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![leaf.der().clone()],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
                )
                .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log: Arc<Mutex<Vec<String>>> = Default::default();
        let log2 = log.clone();
        std::thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let (config, log) = (config.clone(), log2.clone());
                std::thread::spawn(move || {
                    if let Ok(conn) = ServerConnection::new(config) {
                        serve(StreamOwned::new(conn, tcp), &log);
                    }
                });
            }
        });
        Self {
            port,
            ca_file,
            log,
            _dir: dir,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// DER of the fixture's CA (for `PUROWSER_NET_ROOTS`).
    pub fn ca_file(&self) -> &std::path::Path {
        &self.ca_file
    }

    /// `METHOD path` of every request served.
    pub fn requests(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.lines().next().unwrap_or_default().to_string())
            .collect()
    }

    /// Every request served as it came: `METHOD path`, then its header lines in their order, then its body.
    pub fn raw_requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn serve(stream: StreamOwned<ServerConnection, TcpStream>, log: &Mutex<Vec<String>>) {
    let mut r = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut len = 0usize;
        let mut head = vec![];
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
            head.push(h.trim_end().to_string());
        }
        let mut body = vec![0u8; len];
        let _ = r.read_exact(&mut body);
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        log.lock().unwrap().push(format!(
            "{method} {path}\n{}\n{}",
            head.join("\n"),
            String::from_utf8_lossy(&body)
        ));
        let (ctype, body) = match path.split('?').next().unwrap_or_default() {
            "/" => ("text/html", PAGE.to_string()),
            "/app" => ("text/html", APP.to_string()),
            "/detect" => ("text/html", crate::fixtures::detector_page()),
            "/sw.js" => ("application/javascript", SW.to_string()),
            "/sub" => ("text/plain", "sub-ok".to_string()),
            "/sw-fetched" => ("text/plain", "network-via-sw".to_string()),
            "/api/search" => (
                "application/json",
                format!(
                    "{{\"results\":[\"found {}\"]}}",
                    path.split_once("q=").map_or("", |(_, q)| q)
                ),
            ),
            "/api/login" => ("text/plain", "signed in".to_string()),
            p => ("text/plain", format!("ok {p}")),
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let s = r.get_mut();
        if s.write_all(response.as_bytes())
            .and_then(|_| s.flush())
            .is_err()
        {
            return;
        }
    }
}

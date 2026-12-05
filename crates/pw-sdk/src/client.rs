//! Blocking client for the browser's control socket (`pw-protocol`).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pw_protocol::methods::{HelloParams, Method};
use pw_protocol::{ErrorKind, Outcome, PROTOCOL_VERSION, Response, RpcError};
use serde_json::{Value, json};

/// Where the browser writes its socket path, inside the profile directory.
pub const PATH_FILE: &str = "control-socket";

/// Longer than the longest server-side wait (`page.fork_request`, 120 s), so a slow answer is never mistaken
/// for a lost connection.
const READ_TIMEOUT: Duration = Duration::from_secs(150);

/// `~/Library/Application Support/Purowser/default`.
pub fn default_profile() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Purowser/default"))
}

pub fn socket_from_profile(profile: &Path) -> std::io::Result<PathBuf> {
    Ok(PathBuf::from(
        std::fs::read_to_string(profile.join(PATH_FILE))?.trim(),
    ))
}

/// The `hello` token for agent `name`: `name:secret`, with the secret kept in
/// `~/Library/Application Support/Purowser/agents/<name>.secret` (0600, created on first use; shared with the
/// Python client). The browser binds the name to the secret the first time, so nobody else can use the name.
pub fn agent_token(name: &str) -> std::io::Result<String> {
    let home = std::env::var_os("HOME").ok_or_else(|| std::io::Error::other("HOME is not set"))?;
    let dir = PathBuf::from(home).join("Library/Application Support/Purowser/agents");
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let file = dir.join(format!("{name}.secret"));
    let secret = match std::fs::read_to_string(&file) {
        Ok(s) => s.trim().to_string(),
        Err(_) => {
            let mut bytes = [0u8; 32];
            std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
            let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file)?;
            f.write_all(secret.as_bytes())?;
            secret
        }
    };
    Ok(format!("{name}:{secret}"))
}

/// Where to find the socket: a fixed path, or a profile whose socket path is re-read on every connect (the
/// browser may start, or turn agent control on, after this client).
#[derive(Debug, Clone)]
pub enum Endpoint {
    Socket(PathBuf),
    Profile(PathBuf),
    /// The session daemon (`purowserd`) itself, started if it isn't running.
    Daemon(PathBuf),
    /// A headless session of the daemon (`purowserd`): connect to its socket, then `session.attach`.
    Session {
        daemon: PathBuf,
        session: String,
    },
    /// The browser itself, in its own process: each call is handed to this function, no socket. The browser's
    /// built-in assistant reaches its tools this way.
    Local(Local),
}

/// A call made in the browser's own process: the method and its parameters, the result or the browser's error.
pub type LocalCall = dyn Fn(&str, Value) -> Result<Value, RpcError> + Send + Sync;

/// [`Endpoint::Local`]'s function.
#[derive(Clone)]
pub struct Local(pub std::sync::Arc<LocalCall>);

impl std::fmt::Debug for Local {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Local")
    }
}

/// `$TMPDIR/pw/daemon.sock`.
pub fn default_daemon_socket() -> PathBuf {
    std::env::temp_dir().join("pw").join("daemon.sock")
}

/// How long a client waits for a daemon it started to listen.
const DAEMON_START: Duration = Duration::from_secs(5);

/// Connects to the daemon's socket, starting `purowserd` first if nothing listens there. The daemon binary is the
/// one next to this executable (the app bundle), else `purowserd` on `PATH`. It runs in its own process group so
/// it outlives this client. `PUROWSER_NO_AUTOSTART=1` turns this off.
pub fn connect_daemon(socket: &Path) -> std::io::Result<UnixStream> {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    match UnixStream::connect(socket) {
        Err(e) if matches!(e.kind(), NotFound | ConnectionRefused) => {}
        other => return other,
    }
    if std::env::var_os("PUROWSER_NO_AUTOSTART").is_some_and(|v| v != "0") {
        return UnixStream::connect(socket);
    }
    let bin = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("purowserd")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("purowserd"));
    let log = daemon_log();
    let stderr = log
        .as_ref()
        .and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        })
        .map(std::process::Stdio::from)
        .unwrap_or_else(std::process::Stdio::null);
    {
        use std::os::unix::process::CommandExt;
        // A second client racing this one starts a second daemon that exits at once (one per sessions dir).
        std::process::Command::new(&bin)
            .arg("--socket")
            .arg(socket)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .process_group(0)
            .spawn()
            .map_err(|e| {
                std::io::Error::new(e.kind(), format!("starting {}: {e}", bin.display()))
            })?;
    }
    let deadline = std::time::Instant::now() + DAEMON_START;
    loop {
        match UnixStream::connect(socket) {
            Ok(s) => return Ok(s),
            Err(e) if std::time::Instant::now() >= deadline => {
                let hint = log
                    .map(|l| format!("; see {}", l.display()))
                    .unwrap_or_default();
                return Err(std::io::Error::new(
                    e.kind(),
                    format!("the session daemon did not start ({e}){hint}"),
                ));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// `~/Library/Logs/Purowser/purowserd.log`.
fn daemon_log() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("HOME")?).join("Library/Logs/Purowser");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("purowserd.log"))
}

type LastViews = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<String, pw_protocol::types::StateToken>>,
>;

pub struct Client {
    /// The `state` of the last `tree.view` per page, for `view {changes}`: shared with siblings, since the view
    /// and the call that compares with it may run on different connections.
    last_view: LastViews,
    /// Pages a call woke from sleep (its result had `woke: true`; their page state was lost), oldest first. Typed
    /// results (`call`) drop the flag: read it here, and clear it.
    pub woke: Vec<String>,
    endpoint: Endpoint,
    token: String,
    /// What it asks for in `hello` (`pw_protocol::features`).
    features: Vec<String>,
    /// The pace it asks for in `hello` (`with_pace`).
    pace: Option<String>,
    conn: Option<BufReader<UnixStream>>,
    next: i64,
    /// Notifications (`events.subscribe`) that arrived while waiting for a response.
    pushed: std::collections::VecDeque<pw_protocol::Notification>,
    /// A line `next_push` timed out in the middle of; completed by the next read.
    partial: String,
    /// Random per client: request ids stay unique across clients, processes and restarts (the browser keeps
    /// them a day, D-28).
    nonce: String,
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn unavailable(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(
        ErrorKind::EngineCrashed,
        format!(
            "browser not reachable ({e}); open Purowser and turn on Purowser → Allow Agent Control"
        ),
    )
}

impl Client {
    /// Connects lazily, on the first call; `token` is the agent identity (its tabs survive reconnects).
    pub fn new(endpoint: impl Into<Endpoint>, token: impl Into<String>) -> Self {
        Self {
            last_view: Default::default(),
            woke: Vec::new(),
            endpoint: endpoint.into(),
            token: token.into(),
            features: Vec::new(),
            pace: None,
            conn: None,
            next: 1,
            pushed: Default::default(),
            partial: String::new(),
            nonce: random_hex(8),
        }
    }

    /// Asks for `feature` when it says hello (`pw_protocol::features`): before the first call.
    pub fn with_feature(mut self, feature: &str) -> Self {
        if !self.features.iter().any(|f| f == feature) {
            self.features.push(feature.to_string());
        }
        self
    }

    /// Whether it asks for `feature` in `hello`.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Asks for this pace of its input when it says hello (`instant`, `quick` or `person`): before the first call.
    pub fn with_pace(mut self, pace: &str) -> Self {
        self.pace = Some(pace.to_string());
        self
    }

    /// Another connection as the same agent (same endpoint, identity and features), for calls in parallel. It shares
    /// the last views.
    pub fn sibling(&self) -> Self {
        Self {
            last_view: self.last_view.clone(),
            features: self.features.clone(),
            pace: self.pace.clone(),
            ..Self::new(self.endpoint.clone(), self.token.clone())
        }
    }

    /// A sibling that reaches the browser another way (`endpoint`): the same identity, features and last views. The
    /// browser's assistant makes one per call, its endpoint carrying who asked.
    pub fn sibling_with(&self, endpoint: Endpoint) -> Self {
        Self {
            last_view: self.last_view.clone(),
            features: self.features.clone(),
            pace: self.pace.clone(),
            ..Self::new(endpoint, self.token.clone())
        }
    }

    /// The `state` of the last `tree.view` of `page` (by this client or a sibling).
    pub fn last_view(&self, page: &str) -> Option<pw_protocol::types::StateToken> {
        self.last_view
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(page)
            .cloned()
    }

    /// Records `page`'s last `tree.view` state, the base of the next `view {changes}`.
    pub fn set_last_view(&self, page: &str, state: pw_protocol::types::StateToken) {
        self.last_view
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(page.to_string(), state);
    }

    pub fn call<M: Method>(&mut self, params: &M::Params) -> Result<M::Result, RpcError> {
        let params = serde_json::to_value(params).expect("params serialize");
        let value = self.call_raw(M::NAME, params)?;
        serde_json::from_value(value).map_err(|e| {
            RpcError::new(ErrorKind::InvalidRequest, format!("unexpected result: {e}"))
        })
    }

    /// One call. Retried on a fresh connection only if it never reached the browser (e.g. the browser
    /// restarted); an action whose answer was lost is never sent again blindly. Actions and sent requests also
    /// carry a `request_id`, so the browser itself refuses to repeat them (D-28).
    pub fn call_raw(&mut self, method: &str, mut params: Value) -> Result<Value, RpcError> {
        if (method.starts_with("act.")
            || matches!(method, "net.send" | "net.replay" | "net.fetch" | "net.save"))
            && let Some(o) = params.as_object_mut()
            && !o.contains_key("request_id")
        {
            o.insert(
                "request_id".into(),
                json!(format!("c{}-{}", self.nonce, self.next)),
            );
        }
        let page = params
            .get("page")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let result = self.call_once(method, params);
        if let (Ok(v), Some(page)) = (&result, page)
            && v.get("woke") == Some(&Value::Bool(true))
        {
            self.woke.push(page);
        }
        result
    }

    fn call_once(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        match self.try_call(method, params.clone()) {
            Err(Failure::NotSent(_)) => {
                self.conn = None;
                let r = self.try_call(method, params);
                r.map_err(|f| self.rpc_error(f))
            }
            Err(Failure::Lost(e)) => {
                self.conn = None;
                Err(RpcError::new(
                    ErrorKind::Timeout,
                    format!("the browser's answer was lost ({e}); check the page before retrying"),
                ))
            }
            other => other.map_err(|f| self.rpc_error(f)),
        }
    }

    fn rpc_error(&self, f: Failure) -> RpcError {
        match (f, &self.endpoint) {
            (
                Failure::NotSent(e) | Failure::Lost(e),
                Endpoint::Daemon(_) | Endpoint::Session { .. },
            ) => RpcError::new(
                ErrorKind::EngineCrashed,
                format!("session daemon not reachable ({e})"),
            ),
            (f, _) => f.into_rpc(),
        }
    }

    fn try_call(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        if let Endpoint::Local(local) = &self.endpoint {
            return (local.0)(method, params).map_err(Failure::Rpc);
        }
        if self.conn.is_none() {
            self.connect()?;
        }
        self.exchange(method, params)
    }

    fn connect(&mut self) -> Result<(), Failure> {
        let (stream, session) = match &self.endpoint {
            Endpoint::Socket(s) => (UnixStream::connect(s), None),
            Endpoint::Profile(p) => (
                UnixStream::connect(socket_from_profile(p).map_err(Failure::NotSent)?),
                None,
            ),
            Endpoint::Daemon(d) => (connect_daemon(d), None),
            Endpoint::Session { daemon, session } => {
                (connect_daemon(daemon), Some(session.clone()))
            }
            Endpoint::Local(_) => return Ok(()),
        };
        let stream = stream.map_err(Failure::NotSent)?;
        stream
            .set_read_timeout(Some(READ_TIMEOUT))
            .map_err(Failure::NotSent)?;
        self.conn = Some(BufReader::new(stream));
        if let Some(session) = session {
            // Starts the session's host if needed; afterwards this connection talks to the host.
            match self.exchange("session.attach", json!({ "session": session })) {
                Ok(_) => {}
                Err(Failure::Lost(e)) => return Err(Failure::NotSent(e)),
                Err(e) => return Err(e),
            }
        }
        let hello = HelloParams {
            protocol: PROTOCOL_VERSION.into(),
            client: None,
            token: Some(self.token.clone()),
            features: self.features.clone(),
            pace: self.pace.clone(),
        };
        // Saying hello has no side effects: any failure here is safe to retry.
        match self.exchange(
            pw_protocol::methods::Hello::NAME,
            serde_json::to_value(hello).expect("serialize"),
        ) {
            Ok(_) => Ok(()),
            Err(Failure::Lost(e)) => Err(Failure::NotSent(e)),
            Err(e) => Err(e),
        }
    }

    /// The next pushed notification of an `events.subscribe` subscription on this connection, waiting up to
    /// `timeout`. `None` on timeout (or without a connection).
    pub fn next_push(&mut self, timeout: Duration) -> Option<pw_protocol::Notification> {
        if let Some(n) = self.pushed.pop_front() {
            return Some(n);
        }
        let conn = self.conn.as_mut()?;
        let _ = conn
            .get_ref()
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))));
        let got = conn.read_line(&mut self.partial);
        let _ = conn.get_ref().set_read_timeout(Some(READ_TIMEOUT));
        match got {
            Ok(_) if self.partial.ends_with('\n') => {
                serde_json::from_str(&std::mem::take(&mut self.partial)).ok()
            }
            // Timed out (possibly mid-line: kept in `partial`), or the connection ended.
            _ => None,
        }
    }

    fn exchange(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        let id = self.next;
        self.next += 1;
        let conn = self.conn.as_mut().expect("connected");
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(conn.get_mut(), "{line}").map_err(Failure::NotSent)?;
        // Pushed events may come first: kept for `next_push`.
        let reply = loop {
            let mut reply = std::mem::take(&mut self.partial);
            if conn.read_line(&mut reply).map_err(Failure::Lost)? == 0 {
                return Err(Failure::Lost(std::io::ErrorKind::UnexpectedEof.into()));
            }
            match serde_json::from_str::<pw_protocol::Notification>(&reply) {
                Ok(n) => self.pushed.push_back(n),
                Err(_) => break reply,
            }
        };
        let response: Response = serde_json::from_str(&reply).map_err(|e| {
            Failure::Rpc(RpcError::new(
                ErrorKind::InvalidRequest,
                format!("bad reply: {e}"),
            ))
        })?;
        match response.outcome {
            Outcome::Result(v) => Ok(v),
            Outcome::Error(e) => Err(Failure::Rpc(e)),
        }
    }
}

impl From<PathBuf> for Endpoint {
    fn from(socket: PathBuf) -> Self {
        Endpoint::Socket(socket)
    }
}

enum Failure {
    /// Nothing reached the browser (connect / write failed): safe to retry.
    NotSent(std::io::Error),
    /// Sent, but the answer never came: the action may have happened.
    Lost(std::io::Error),
    Rpc(RpcError),
}

impl Failure {
    fn into_rpc(self) -> RpcError {
        match self {
            Failure::NotSent(e) | Failure::Lost(e) => unavailable(e),
            Failure::Rpc(e) => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view on one connection is the base of `view {changes}` on another: the MCP server runs parallel calls
    /// on siblings.
    #[test]
    fn siblings_share_last_views() {
        let a = Client::new(PathBuf::from("/nonexistent/socket"), "t");
        let b = a.sibling();
        use pw_protocol::types::StateToken;
        a.set_last_view("p1.1", StateToken("s:1".into()));
        assert_eq!(b.last_view("p1.1"), Some(StateToken("s:1".into())));
        b.set_last_view("p1.1", StateToken("s:2".into()));
        assert_eq!(a.last_view("p1.1"), Some(StateToken("s:2".into())));
        assert_eq!(
            Client::new(PathBuf::from("/x"), "t").last_view("p1.1"),
            None
        );
    }
}

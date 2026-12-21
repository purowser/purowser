//! `purowserd`: the session daemon. Each session is a profile directory served by its own
//! headless engine host (the app in `--headless` mode). The daemon creates, lists, starts, stops and deletes
//! sessions and connects clients to them (`session.attach`); it holds no state that the session directories
//! don't: started fresh, it finds running hosts by their profile locks and works with them again.
//!
//! ```text
//! purowserd [--root <sessions dir>] [--socket <path>] [--host <purowser binary>] [--speculative-workflows]
//! ```
//! `--speculative-workflows` turns that feature on for every connection to its sessions (`pw_protocol::features`).
//! Clients (`pw`, `purowser-mcp`) start it when nothing listens on its socket.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pw_protocol::methods::{self as m, Method};
use pw_protocol::types::SessionId;
use pw_protocol::{ErrorKind, Id, Outcome, PROTOCOL_VERSION, Request, Response, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Rpc<T> = Result<T, RpcError>;

/// Written by the app into a profile it serves: where its control socket is.
const PATH_FILE: &str = "control-socket";
const LOCK_FILE: &str = "profile.lock";
/// The daemon's record of a session (name, creation time). Not `session.json`: that is the host's saved tabs.
const META_FILE: &str = "session-meta.json";
const PID_FILE: &str = "host.pid";
/// The session should be running: its host is restarted if it dies. Removed by `session.close` / `delete`, and by
/// a host whose time (`max_minutes`) is up.
const WANTED_FILE: &str = "host.wanted";
/// Why the daemon stopped restarting the host.
const FAILED_FILE: &str = "host.failed";
/// Restarts within `RESTART_WINDOW` before the daemon gives up on a host.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(600);
const HEALTH_EVERY: Duration = Duration::from_secs(5);
const HOST_START: Duration = Duration::from_secs(20);

struct Config {
    root: PathBuf,
    host: PathBuf,
}

static CONFIG: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
/// Serializes starts / stops of the same session across client threads.
static STARTING: Mutex<()> = Mutex::new(());

fn config() -> Config {
    let (root, host) = CONFIG.lock().unwrap().clone().expect("configured");
    Config { root, host }
}

#[derive(Serialize, Deserialize)]
struct Meta {
    name: String,
    created: u64,
    #[serde(default)]
    limits: m::SessionLimits,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn rpc_err(kind: ErrorKind, msg: impl Into<String>) -> RpcError {
    RpcError::new(kind, msg)
}

// ── Sessions on disk ────────────────────────────────────────────────────────────────────────────────────────

fn valid_id(id: &str) -> bool {
    id.len() <= 32 && !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn session_dir(id: &SessionId) -> Rpc<PathBuf> {
    if !valid_id(&id.0) {
        return Err(rpc_err(ErrorKind::InvalidRequest, "not a session id"));
    }
    let dir = config().root.join(&id.0);
    if !dir.join(META_FILE).exists() {
        return Err(rpc_err(
            ErrorKind::InvalidRequest,
            format!("no session `{}`", id.0),
        ));
    }
    Ok(dir)
}

/// A host is running exactly when it holds the profile lock (liveness by lock, never by pid).
fn running(dir: &Path) -> bool {
    let Ok(f) = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))
    else {
        return false;
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(_) => true,
    }
}

fn info(id: &SessionId, dir: &Path) -> m::SessionInfo {
    let meta: Option<Meta> = std::fs::read(dir.join(META_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let (name, created, limits) = meta
        .map(|m| (m.name, m.created, m.limits))
        .unwrap_or_default();
    m::SessionInfo {
        session: id.clone(),
        name,
        created,
        running: running(dir),
        limits,
        failed: std::fs::read_to_string(dir.join(FAILED_FILE)).ok(),
    }
}

fn random_id() -> String {
    let mut bytes = [0u8; 6];
    if let Ok(mut f) = File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut f, &mut bytes);
    }
    format!(
        "s{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

// ── Hosts ───────────────────────────────────────────────────────────────────────────────────────────────────

/// Starts the session's host unless it runs, and waits until its control socket answers.
fn ensure_host(id: &SessionId) -> Rpc<PathBuf> {
    let dir = session_dir(id)?;
    let _guard = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if !running(&dir) {
        let _ = std::fs::remove_file(dir.join(PATH_FILE));
        let log = File::create(dir.join("host.log"))
            .map_err(|e| rpc_err(ErrorKind::EngineCrashed, e.to_string()))?;
        let mut cmd = Command::new(config().host);
        // No URL: the host brings back the session's saved tabs (cold restore), or opens an empty one.
        cmd.arg("--headless")
            .arg("--profile")
            .arg(&dir)
            .args(SHARE.lock().unwrap().then_some(SHARE_PASSWORDS))
            // Speculative workflows on for the sessions' connections.
            .args(
                SPECULATIVE
                    .lock()
                    .unwrap()
                    .then_some(pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG),
            )
            // The user's answers to what agents ask, fixed for the sessions (D-42).
            .args(
                APPROVALS
                    .lock()
                    .unwrap()
                    .iter()
                    .flat_map(|a| [pw_core::approvals::FLAG.to_string(), a.clone()]),
            )
            // What agents may do on sites, fixed for the sessions (D-49).
            .args(
                SITE_POLICIES
                    .lock()
                    .unwrap()
                    .iter()
                    .flat_map(|s| [pw_core::site_policies::FLAG.to_string(), s.clone()]),
            )
            .env_remove("PUROWSER_MAX_PAGES")
            .env_remove("PUROWSER_MAX_MINUTES");
        // The session's limits, applied by the host.
        let limits = info(id, &dir).limits;
        if let Some(n) = limits.max_pages {
            cmd.env("PUROWSER_MAX_PAGES", n.to_string());
        }
        if let Some(n) = limits.max_minutes {
            cmd.env("PUROWSER_MAX_MINUTES", n.to_string());
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
        // Own session: the host outlives the daemon (hot durability) and isn't hit by its signals.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| rpc_err(ErrorKind::EngineCrashed, format!("starting the host: {e}")))?;
        let _ = std::fs::write(dir.join(PID_FILE), child.id().to_string());
        // Not waited on: launchd reaps it if the daemon goes first.
        std::mem::forget(child);
    }
    let _ = std::fs::write(dir.join(WANTED_FILE), b"");
    let _ = std::fs::remove_file(dir.join(FAILED_FILE));
    let deadline = Instant::now() + HOST_START;
    loop {
        if let Ok(path) = std::fs::read_to_string(dir.join(PATH_FILE)) {
            let socket = PathBuf::from(path.trim());
            if UnixStream::connect(&socket).is_ok() {
                return Ok(socket);
            }
        }
        if Instant::now() > deadline {
            return Err(rpc_err(
                ErrorKind::EngineCrashed,
                "the session's host did not start; see host.log",
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn stop_host(dir: &Path) {
    // Stopped on purpose: not restarted.
    let _ = std::fs::remove_file(dir.join(WANTED_FILE));
    if !running(dir) {
        return;
    }
    if let Some(pid) = std::fs::read_to_string(dir.join(PID_FILE))
        .ok()
        .and_then(|p| p.trim().parse::<i32>().ok())
    {
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(5);
        while running(dir) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if running(dir) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// The session's site data lives in WebKit's own folder, outside the session directory: the host binary deletes it
/// (`--remove-data`). If that fails the session stays, so its data is never left behind unreachable.
fn remove_site_data(dir: &Path) -> Rpc<()> {
    let out = Command::new(config().host)
        .arg("--remove-data")
        .arg("--profile")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|e| rpc_err(ErrorKind::EngineCrashed, format!("removing site data: {e}")))?;
    if out.status.success() {
        return Ok(());
    }
    Err(rpc_err(
        ErrorKind::EngineCrashed,
        format!(
            "the session's site data could not be removed, so it was kept: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    ))
}

// ── Methods ─────────────────────────────────────────────────────────────────────────────────────────────────

fn params<P: serde::de::DeserializeOwned>(v: Value) -> Rpc<P> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v)
        .map_err(|e| rpc_err(ErrorKind::InvalidRequest, format!("bad params: {e}")))
}

fn out<T: Serialize>(v: T) -> Rpc<Value> {
    Ok(serde_json::to_value(v).expect("serializes"))
}

const METHODS: &[&str] = &[
    m::Hello::NAME,
    m::SessionCreate::NAME,
    m::SessionList::NAME,
    m::SessionOpen::NAME,
    m::SessionClose::NAME,
    m::SessionDelete::NAME,
    m::SessionAttach::NAME,
];

fn call(method: &str, p: Value) -> Rpc<Value> {
    match method {
        n if n == m::Hello::NAME => out(json!({
            "protocol": PROTOCOL_VERSION,
            "capabilities": { "platform": "macos", "engine": "webkit", "engine_version": "", "headless": true,
                              "trusted_input": true, "methods": METHODS },
            "agent": { "id": "daemon" },
        })),
        n if n == m::SessionCreate::NAME => {
            let p: m::SessionCreateParams = params(p)?;
            let name: String = p
                .name
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect();
            let id = SessionId(random_id());
            let dir = config().root.join(&id.0);
            std::fs::create_dir_all(&dir)
                .map_err(|e| rpc_err(ErrorKind::EngineCrashed, e.to_string()))?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok();
            let meta = serde_json::to_vec_pretty(&Meta {
                name,
                created: now_ms(),
                limits: p.limits,
            })
            .expect("serializes");
            std::fs::write(dir.join(META_FILE), meta)
                .map_err(|e| rpc_err(ErrorKind::EngineCrashed, e.to_string()))?;
            ensure_host(&id)?;
            out(info(&id, &dir))
        }
        n if n == m::SessionList::NAME => {
            let mut sessions: Vec<m::SessionInfo> = std::fs::read_dir(config().root)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().join(META_FILE).exists())
                .map(|e| {
                    let id = SessionId(e.file_name().to_string_lossy().into_owned());
                    info(&id, &e.path())
                })
                .collect();
            sessions.sort_by_key(|s| s.created);
            out(m::SessionListResult { sessions })
        }
        n if n == m::SessionOpen::NAME => {
            let p: m::SessionRef = params(p)?;
            ensure_host(&p.session)?;
            out(info(&p.session, &session_dir(&p.session)?))
        }
        n if n == m::SessionClose::NAME => {
            let p: m::SessionRef = params(p)?;
            stop_host(&session_dir(&p.session)?);
            out(m::Empty {})
        }
        n if n == m::SessionDelete::NAME => {
            let p: m::SessionRef = params(p)?;
            let dir = session_dir(&p.session)?;
            stop_host(&dir);
            remove_site_data(&dir)?;
            std::fs::remove_dir_all(&dir)
                .map_err(|e| rpc_err(ErrorKind::EngineCrashed, e.to_string()))?;
            out(m::Empty {})
        }
        other => Err(rpc_err(
            ErrorKind::Unsupported,
            format!("unknown method `{other}`; attach to a session first"),
        )
        .with("capability", other)),
    }
}

// ── Connections ─────────────────────────────────────────────────────────────────────────────────────────────

fn serve(stream: UnixStream) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        // Only session commands come through here. After attach the pipe streams bytes.
        match pw_protocol::envelope::read_limited(&mut reader, &mut line, 1 << 20) {
            Ok(true) => {}
            Ok(false) | Err(_) => return,
        }
        if line.trim().is_empty() {
            continue;
        }
        let (response, attach) = match serde_json::from_str::<Request>(&line) {
            Ok(req) if req.method == m::SessionAttach::NAME => {
                let id = req.id.clone();
                let attached = params::<m::SessionRef>(req.params).and_then(|p| {
                    let socket = ensure_host(&p.session)?;
                    let upstream = UnixStream::connect(&socket).map_err(|e| {
                        rpc_err(ErrorKind::EngineCrashed, format!("host unreachable: {e}"))
                    })?;
                    Ok((info(&p.session, &session_dir(&p.session)?), upstream))
                });
                match attached {
                    Ok((info, upstream)) => (Response::ok(id, info), Some(upstream)),
                    Err(e) => (Response::err(Some(id), e), None),
                }
            }
            Ok(req) => {
                let id = req.id.clone();
                let r = match call(&req.method, req.params) {
                    Ok(v) => Response {
                        jsonrpc: Default::default(),
                        id: Some(id),
                        outcome: Outcome::Result(v),
                    },
                    Err(e) => Response::err(Some(id), e),
                };
                (r, None)
            }
            Err(e) => (
                Response::err(
                    None::<Id>,
                    rpc_err(
                        ErrorKind::InvalidRequest,
                        format!("not a JSON-RPC 2.0 request: {e}"),
                    ),
                ),
                None,
            ),
        };
        if writeln!(
            writer,
            "{}",
            serde_json::to_string(&response).unwrap_or_default()
        )
        .is_err()
        {
            return;
        }
        if let Some(upstream) = attach {
            // From here on this connection is the host's: copy both ways until either side closes.
            pipe(reader, writer, upstream);
            return;
        }
    }
}

fn pipe(mut client_in: BufReader<UnixStream>, mut client_out: UnixStream, upstream: UnixStream) {
    let Ok(mut up_in) = upstream.try_clone() else {
        return;
    };
    let mut up_out = upstream;
    let back = std::thread::spawn(move || {
        let _ = std::io::copy(&mut up_in, &mut client_out);
        let _ = client_out.shutdown(std::net::Shutdown::Both);
    });
    // Bytes the line reader already buffered go first.
    let buffered = client_in.buffer().to_vec();
    if up_out.write_all(&buffered).is_ok() {
        client_in.consume(buffered.len());
        let _ = std::io::copy(&mut client_in, &mut up_out);
    }
    let _ = up_out.shutdown(std::net::Shutdown::Both);
    let _ = back.join();
}

fn default_socket() -> PathBuf {
    std::env::temp_dir().join("pw").join("daemon.sock")
}

/// `$PUROWSER_SESSIONS`, else `~/Library/Application Support/Purowser/sessions`.
fn default_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PUROWSER_SESSIONS") {
        return Some(dir.into());
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Purowser/sessions"))
}

/// The flag that lets the sessions' agents sign in with the user's saved passwords (passed on to each host).
const SHARE_PASSWORDS: &str = "--share-passwords-with-agents";
static SHARE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
/// `--approval <name>=<answer>` (D-42), passed on to each host, where it overrides the session's own file.
static APPROVALS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// `--site-policy <site>=<policy>` (D-49), passed on to each host, where it overrides the session's own file.
static SITE_POLICIES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// `--speculative-workflows` (`pw_protocol::features`), passed on to each host: its connections have the feature.
static SPECULATIVE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Whether this process is an Intel program running on Apple silicon (translated by Rosetta).
#[cfg(target_os = "macos")]
fn translated() -> bool {
    let mut value: i32 = 0;
    let mut size = size_of::<i32>();
    // An Intel Mac doesn't know the name: the call fails.
    let asked = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    asked == 0 && value == 1
}

/// What an Intel program starts on Apple silicon runs translated as well: a daemon started by one would run every
/// session's browser that way, slower. So it starts over as a program of this Mac's own kind, once (a build for Intel
/// alone stays as it is).
#[cfg(target_os = "macos")]
fn start_over_natively() {
    const TRIED: &str = "PUROWSER_NATIVE_TRIED";
    if std::env::var_os(TRIED).is_some() || !translated() {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        // Doesn't return unless it failed.
        let _ = Command::new("/usr/bin/arch")
            .args(["-arm64", "-x86_64"])
            .arg(me)
            .args(std::env::args_os().skip(1))
            .env(TRIED, "1")
            .exec();
    }
}

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    start_over_natively();
    let mut root = default_root();
    let mut socket = default_socket();
    // In the app bundle, the host is the app binary next to this one.
    let mut host = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("purowser")));
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        // Agents in the sessions may sign in with the user's saved passwords (typed by the browser on the
        // sites the user allows, never seen).
        if a == SHARE_PASSWORDS {
            *SHARE.lock().unwrap() = true;
            continue;
        }
        if a == pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG {
            *SPECULATIVE.lock().unwrap() = true;
            continue;
        }
        let v = it.next();
        match (a.as_str(), v) {
            (pw_core::approvals::FLAG, Some(v)) => {
                if let Err(e) = pw_core::approvals::parse_flag(&v) {
                    eprintln!("purowserd: {e}");
                    return ExitCode::FAILURE;
                }
                APPROVALS.lock().unwrap().push(v);
            }
            (pw_core::site_policies::FLAG, Some(v)) => {
                if let Err(e) = pw_core::site_policies::parse_flag(&v) {
                    eprintln!("purowserd: {e}");
                    return ExitCode::FAILURE;
                }
                SITE_POLICIES.lock().unwrap().push(v);
            }
            ("--root", Some(v)) => root = Some(v.into()),
            ("--socket", Some(v)) => socket = v.into(),
            ("--host", Some(v)) => host = Some(v.into()),
            _ => {
                eprintln!(
                    "usage: purowserd [--root <dir>] [--socket <path>] [--host <purowser binary>] \
                     [--share-passwords-with-agents] [--approval <name>=<ask|allow|refuse>]... \
                     [--site-policy <site>=<allow|ask|read-only|block>]... [--speculative-workflows]"
                );
                return ExitCode::FAILURE;
            }
        }
    }
    let (Some(root), Some(host)) = (root, host) else {
        eprintln!("purowserd: no sessions directory (HOME unset?) or host binary");
        return ExitCode::FAILURE;
    };
    if let Err(e) = std::fs::create_dir_all(&root) {
        eprintln!("purowserd: {}: {e}", root.display());
        return ExitCode::FAILURE;
    }
    // One daemon per sessions directory.
    let lock = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("daemon.lock"))
    {
        Ok(f) if f.try_lock().is_ok() => f,
        _ => {
            eprintln!("purowserd: another daemon serves {}", root.display());
            return ExitCode::FAILURE;
        }
    };
    *CONFIG.lock().unwrap() = Some((root, host));
    if let Some(dir) = socket.parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("purowserd: {}: {e}", socket.display());
            return ExitCode::FAILURE;
        }
    };
    let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
    eprintln!("purowserd: listening on {}", socket.display());
    stop_orphans();
    std::thread::Builder::new()
        .name("pw-health".into())
        .spawn(health)
        .ok();
    // Only the accept loop adds connections. Each serving thread releases its place on exit,
    // including failed handshakes, broken pipes and failed thread creation.
    let connections = std::sync::Arc::new(());
    for stream in listener.incoming().flatten() {
        if std::sync::Arc::strong_count(&connections) > 128 {
            continue;
        }
        let connection = connections.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            serve(stream);
            drop(connection);
        });
    }
    drop(lock);
    ExitCode::SUCCESS
}

// ── Health ──────────────────────────────────────────────────────────────────────────────────────────────

/// Keeps wanted sessions running: a host that died (a crash, `kill -9`) is started again, at most `MAX_RESTARTS`
/// times in `RESTART_WINDOW`; then the session is marked failed and left stopped until it's opened again.
fn health() {
    let mut restarts: std::collections::HashMap<String, Vec<Instant>> = Default::default();
    loop {
        std::thread::sleep(HEALTH_EVERY);
        let dirs: Vec<PathBuf> = std::fs::read_dir(config().root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|d| d.join(META_FILE).exists() && d.join(WANTED_FILE).exists())
            .collect();
        for dir in dirs {
            if running(&dir) {
                continue;
            }
            let id = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let recent = restarts.entry(id.clone()).or_default();
            recent.retain(|t| t.elapsed() < RESTART_WINDOW);
            if recent.len() >= MAX_RESTARTS {
                let why = format!(
                    "its host stopped {MAX_RESTARTS} times in {} minutes; see host.log",
                    RESTART_WINDOW.as_secs() / 60
                );
                eprintln!("purowserd: {id}: {why}");
                let _ = std::fs::write(dir.join(FAILED_FILE), &why);
                let _ = std::fs::remove_file(dir.join(WANTED_FILE));
                continue;
            }
            recent.push(Instant::now());
            eprintln!("purowserd: {id}: its host stopped; starting it again");
            if let Err(e) = ensure_host(&SessionId(id.clone())) {
                eprintln!("purowserd: {id}: {}", e.message);
            }
        }
    }
}

/// Hosts left running for sessions that no longer exist (their directory was removed while no daemon ran).
fn stop_orphans() {
    let root = config().root;
    let Ok(out) = Command::new("ps").args(["-Ao", "pid=,command="]).output() else {
        return;
    };
    let marker = format!("--profile {}/", root.display());
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let line = line.trim_start();
        let Some((pid, command)) = line.split_once(' ') else {
            continue;
        };
        let Some(rest) = command.split_once(&marker).map(|(_, r)| r) else {
            continue;
        };
        if !command.contains("--headless") {
            continue;
        }
        let id = rest.split(['/', ' ']).next().unwrap_or_default();
        if valid_id(id)
            && !root.join(id).join(META_FILE).exists()
            && let Ok(pid) = pid.trim().parse::<i32>()
        {
            eprintln!("purowserd: stopping the host of removed session {id}");
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oversized_session_request_closes_the_connection() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let worker = std::thread::spawn(move || serve(server));
        let _ = client.write_all(&vec![b'x'; (1 << 20) + 1]);
        let _ = client.shutdown(std::net::Shutdown::Write);
        let mut answer = String::new();
        let _ = BufReader::new(client).read_line(&mut answer);
        worker.join().unwrap();
        assert!(answer.is_empty(), "{answer}");
    }

    #[test]
    fn session_ids() {
        assert!(valid_id("s0a1b2c3d4e5"));
        for bad in ["", "../x", "a/b", "s 1", &"x".repeat(33)] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(valid_id(&random_id()));
    }
}

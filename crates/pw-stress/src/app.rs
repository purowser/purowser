//! Launches the app bundle (built with test hooks) on a temporary profile and drives it through the hooks client.

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use pw_hooks::{Client, Command};
use serde_json::Value;

pub struct App {
    child: Child,
    client: Client,
    profile: tempfile::TempDir,
}

/// Path of the hook-enabled bundle, from `PUROWSER_APP` (set by `cargo xtask it`).
pub fn bundle_path() -> Option<PathBuf> {
    std::env::var_os("PUROWSER_APP").map(PathBuf::from)
}

pub fn binary(bundle: &Path) -> PathBuf {
    bundle.join("Contents/MacOS/purowser")
}

impl App {
    /// Launches with `args` (e.g. a URL) on a fresh profile.
    pub fn launch(args: &[&str]) -> Self {
        let profile = tempfile::tempdir().expect("temp profile");
        Self::launch_in(profile, args)
    }

    pub fn launch_in(profile: impl Into<tempfile::TempDir>, args: &[&str]) -> Self {
        Self::launch_with(profile.into(), args, &[])
    }

    /// Launches with extra environment variables (e.g. `PUROWSER_NET_HOSTS`).
    pub fn launch_env(args: &[&str], env: &[(&str, &str)]) -> Self {
        let profile = tempfile::tempdir().expect("temp profile");
        Self::launch_with(profile, args, env)
    }

    /// `launch_env` on a profile prepared by the test.
    pub fn launch_env_in(
        profile: impl Into<tempfile::TempDir>,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Self {
        Self::launch_with(profile.into(), args, env)
    }

    fn launch_with(profile: tempfile::TempDir, args: &[&str], env: &[(&str, &str)]) -> Self {
        let bundle = bundle_path().expect("PUROWSER_APP not set; run through `cargo xtask it`");
        // An agent's held send goes on its own key, as before the user's yes was asked (D-50), unless the test asks
        // for that itself (`--approval sends=…`).
        let sends: &[&str] = if args.iter().any(|a| a.starts_with("sends=")) {
            &[]
        } else {
            &["--approval", "sends=allow"]
        };
        let child = Process::new(binary(&bundle))
            .arg("--profile")
            .arg(profile.path())
            .args(sends)
            .args(args)
            // Never the user's Downloads folder: the profile's own (a test may override it).
            .env("PUROWSER_DOWNLOADS_DIR", profile.path().join("downloads"))
            // Nor the agents' folder in the home directory.
            .env("PUROWSER_AGENTS_DIR", profile.path().join("agents"))
            // Tests answer agents' questions in the bar through hooks (a test may say no one does).
            .env("PUROWSER_TEST_ANSWERS", "1")
            // Web notifications go to a list, never to Notification Center.
            .env("PUROWSER_TEST_NOTIFICATIONS", "1")
            // The key for sealed passwords stays in the test profile, never in the Keychain.
            .env("PUROWSER_TEST_KEYS", "1")
            // A copied password goes to a stand-in, never the user's clipboard.
            .env("PUROWSER_TEST_CLIPBOARD", "1")
            // Its windows never take the front, and nobody sees them. To watch a test by eye, run it with
            // `PUROWSER_BACKGROUND=shown`; a test may ask for that itself.
            .env(
                "PUROWSER_BACKGROUND",
                std::env::var("PUROWSER_BACKGROUND").unwrap_or_else(|_| "1".into()),
            )
            // The interface in English, whatever the Mac speaks, unless the run asks for another (`PUROWSER_UI_LANG`);
            // a test may ask for another, or "" for the profile's choice.
            .env(
                "PUROWSER_UI_LANG",
                std::env::var("PUROWSER_UI_LANG").unwrap_or_else(|_| "en".into()),
            )
            .envs(env.iter().copied())
            .env("PUROWSER_NO_DIALOGS", "1")
            .stdout(Stdio::null())
            .stderr(if std::env::var_os("PUROWSER_TEST_LOG").is_some() {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .expect("launch app");
        let client = Client::connect(profile.path(), Duration::from_secs(10))
            .expect("connect to test hooks");
        let mut app = Self {
            child,
            client,
            profile,
        };
        // The hook socket is up before applicationDidFinishLaunching opens the first window.
        app.until("first window", |s| {
            s["windows"][0]["tabs"]
                .as_array()
                .is_some_and(|t| !t.is_empty())
        });
        // Its store is made by now: noted, so a run killed before it removes it can be cleaned up by its id.
        note_store(app.profile.path());
        app
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn profile(&self) -> &Path {
        self.profile.path()
    }

    pub fn call(&mut self, command: Command) -> Value {
        match self.client.call(command.clone()) {
            Ok(v) => v,
            Err(e) => panic!("hook {command:?} failed: {e}"),
        }
    }

    pub fn try_call(&mut self, command: Command) -> Result<Value, String> {
        self.client.call(command)
    }

    pub fn state(&mut self) -> Value {
        self.call(Command::State)
    }

    pub fn seq(&mut self) -> u64 {
        self.state()["seq"].as_u64().unwrap_or(0)
    }

    /// Tabs of the key (or first) window.
    pub fn tabs(&mut self) -> Vec<Value> {
        let s = self.state();
        let windows = s["windows"].as_array().cloned().unwrap_or_default();
        let w = windows
            .iter()
            .find(|w| w["key"] == true)
            .or(windows.first())
            .cloned()
            .unwrap_or(Value::Null);
        w["tabs"].as_array().cloned().unwrap_or_default()
    }

    pub fn active_tab(&mut self) -> Value {
        self.tabs()
            .into_iter()
            .find(|t| t["active"] == true)
            .unwrap_or(Value::Null)
    }

    /// Waits for `kind` on `tab` (active tab when `None`) after `after`; returns the event's seq.
    pub fn wait(&mut self, tab: Option<u64>, kind: &str, after: u64) -> u64 {
        let r = self.call(Command::Wait {
            tab,
            kind: kind.into(),
            after,
            timeout_ms: Some(10_000),
        });
        r["seq"].as_u64().unwrap_or(0)
    }

    /// Polls `check` against fresh state until it returns true or 10 s pass.
    pub fn until(&mut self, what: &str, mut check: impl FnMut(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let s = self.state();
            if check(&s) {
                return s;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("timed out waiting for {what}; last state: {s:#}");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Polls `js` in `tab`'s page (the active one when `None`) until it is true or 10 s pass.
    pub fn until_eval(&mut self, tab: Option<u64>, js: &str, what: &str) {
        let start = Instant::now();
        loop {
            let v = self.call(Command::Eval { tab, js: js.into() });
            // The page's answer as text (`description`): a true boolean is "1".
            if v == "1" || v == "true" {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("timed out waiting for {what}; last value: {v}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn eval(&mut self, js: &str) -> String {
        self.call(Command::Eval {
            tab: None,
            js: js.into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    }

    /// Clean quit. A test's: the app crashing on its way out fails it.
    pub fn quit(self) {
        if let Err(crash) = self.quit_checked() {
            panic!("{crash}");
        }
    }

    /// Clean quit, saying whether the app crashed on its way out (a measuring run goes on to its report).
    pub fn quit_checked(mut self) -> Result<(), String> {
        let _ = self.client.call(Command::Quit);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Ok(Some(status)) = self.child.try_wait() {
                return quit_cleanly(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        kill(&mut self.child).map_or(Ok(()), quit_cleanly)
    }
}

/// A profile kept past its app for a relaunch (or for reading its files). Dropped unused, it goes with its WebKit
/// data store; relaunched (`App::launch_in`), the new app owns it.
pub struct KeptProfile(Option<tempfile::TempDir>);

impl std::ops::Deref for KeptProfile {
    type Target = tempfile::TempDir;
    fn deref(&self) -> &tempfile::TempDir {
        self.0.as_ref().expect("kept profile")
    }
}

impl From<KeptProfile> for tempfile::TempDir {
    fn from(mut kept: KeptProfile) -> Self {
        kept.0.take().expect("kept profile")
    }
}

impl Drop for KeptProfile {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            remove_store(dir.path());
        }
    }
}

impl App {
    /// Clean quit, keeping the profile for a relaunch.
    pub fn quit_keep_profile(mut self) -> KeptProfile {
        let _ = self.client.call(Command::Quit);
        if let Some(Err(crash)) =
            wait_exit(&mut self.child, Duration::from_secs(5)).map(quit_cleanly)
        {
            panic!("{crash}");
        }
        self.take_profile()
    }

    /// `kill -9`, keeping the profile for a relaunch.
    pub fn kill_keep_profile(mut self) -> KeptProfile {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.take_profile()
    }

    fn take_profile(mut self) -> KeptProfile {
        let _ = self.child.try_wait();
        KeptProfile(Some(std::mem::replace(
            &mut self.profile,
            tempfile::tempdir().expect("temp dir"),
        )))
    }
}

/// The app's end, once it has ended by itself (`None`: it didn't in time, and was killed).
fn wait_exit(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    kill(child)
}

/// An app that didn't end in time, killed. `Some`: it had ended by itself after all, just then (how, the caller
/// still checks); `None`: this kill ended it.
fn kill(child: &mut Child) -> Option<std::process::ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    let _ = child.kill();
    let status = child.wait().ok()?;
    (status.signal() != Some(9)).then_some(status)
}

/// A quit the app asked for ends the process by itself: a signal is a crash on the way out (an abort as storage
/// is torn down, say), which puts a crash report, and the system's "quit unexpectedly" alert, on the screen.
fn quit_cleanly(status: std::process::ExitStatus) -> Result<(), String> {
    use std::os::unix::process::ExitStatusExt;
    match status.signal() {
        Some(signal) => Err(format!(
            "the app crashed as it quit (signal {signal}): see ~/Library/Logs/DiagnosticReports"
        )),
        None => Ok(()),
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        remove_store(self.profile.path());
    }
}

/// The ledger of the WebKit stores test runs made: one store id a line. `cargo xtask clean-stores --delete` removes
/// the stores it names that a run left behind (one killed before it could remove its own), and no other.
pub fn store_ledger() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/purowser-tests/stores.txt"))
}

/// A test profile's store id, as the browser wrote it (`datastore.id`), when it is one.
fn store_id(profile: &Path) -> Option<String> {
    let id = std::fs::read_to_string(profile.join("datastore.id")).ok()?;
    let id = id.trim().to_ascii_lowercase();
    (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(id)
}

/// Notes a test profile's store in the ledger (`store_ledger`), once.
pub fn note_store(profile: &Path) {
    use std::io::Write;
    let (Some(id), Some(ledger)) = (store_id(profile), store_ledger()) else {
        return;
    };
    let known = std::fs::read_to_string(&ledger).unwrap_or_default();
    if known.lines().any(|l| l.trim() == id) {
        return;
    }
    if let Some(dir) = ledger.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&ledger)
    {
        let _ = writeln!(file, "{id}");
    }
}

/// Test profiles are thrown away, and so is their WebKit data store, which WebKit keeps outside the profile
/// (`~/Library/WebKit/<bundle id>/WebsiteDataStore/<id>`); left alone, every test run leaves one behind.
pub fn remove_store(profile: &Path) {
    // And the test hooks' socket, which lives outside the profile too (a browser ended at once leaves it: thousands
    // had gathered in the temporary folder).
    let _ = std::fs::remove_file(pw_hooks::socket_path(profile));
    note_store(profile);
    let Some(id) = store_id(profile) else {
        return;
    };
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let store = PathBuf::from(home)
        .join("Library/WebKit/dev.purowser.Purowser/WebsiteDataStore")
        .join(id);
    let _ = std::fs::remove_dir_all(&store);
    // WebKit's network process outlives the app for a moment and can write the store again, making the folder
    // anew: it goes once more a little later. By a process of its own, not a thread: a run of one test is over
    // before then, and its thread with it (250 stores, over a gigabyte, had gathered in a day of such runs).
    let _ = std::process::Command::new("/bin/sh")
        .args(["-c", r#"sleep 2; rm -rf "$0"; sleep 4; rm -rf "$0""#])
        .arg(&store)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// `remove_store` for every session directory under a daemon's sessions root.
pub fn remove_session_stores(root: &Path) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        remove_store(&entry.path());
    }
}

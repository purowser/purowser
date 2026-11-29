//! Diagnostic log in `<profile>/logs/purowser.log`. Lines go through a channel to a writer thread (no file IO
//! on the main thread); the file rotates to `purowser.1.log` at 5 MB. Debug builds also echo to stderr.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

const MAX_BYTES: u64 = 5 * 1024 * 1024;

static SINK: OnceLock<std::sync::Mutex<Sender<String>>> = OnceLock::new();
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// `<profile>/logs`, once `init` ran.
pub fn dir() -> Option<&'static PathBuf> {
    DIR.get()
}

pub fn init(profile: PathBuf) {
    let dir = profile.join("logs");
    let _ = DIR.set(dir.clone());
    let (tx, rx) = channel::<String>();
    let _ = SINK.set(std::sync::Mutex::new(tx));
    let _ = std::thread::Builder::new()
        .name("pw-log".into())
        .spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("purowser.log");
            let open = || {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
            };
            let Ok(mut file) = open() else { return };
            for line in rx {
                if file.metadata().map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
                    let _ = std::fs::rename(&path, dir.join("purowser.1.log"));
                    match open() {
                        Ok(f) => file = f,
                        Err(_) => return,
                    }
                }
                let _ = writeln!(file, "{line}");
            }
        });
}

/// Logs one line with a UTC timestamp (seconds since the epoch, millisecond precision).
pub fn log(message: impl AsRef<str>) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let line = format!(
        "{}.{:03} {}",
        now.as_secs(),
        now.subsec_millis(),
        message.as_ref()
    );
    if cfg!(debug_assertions) {
        eprintln!("{line}");
    }
    if let Some(tx) = SINK.get()
        && let Ok(tx) = tx.lock()
    {
        let _ = tx.send(line);
    }
}

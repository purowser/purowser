//! Session persistence: a versioned JSON snapshot of windows and tabs, written atomically.
//!
//! The user's browser saves only human tabs (agent tabs there belong to their agents and are not restored on
//! relaunch). A headless session saves its agent tabs too, with their owner, so a cold start brings them back.
//! Tab state (`interactionState`, ~1 KB) is stored inline as base64 next to the URL fallback.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const FILE: &str = "session.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    pub windows: Vec<WindowState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// Index of the active tab in `tabs`.
    pub active: usize,
    pub tabs: Vec<TabState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TabState {
    pub url: String,
    pub title: String,
    /// The agent that owns the tab (headless sessions); absent for the user's tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "b64")]
    pub state: Option<Vec<u8>>,
    /// Above every element ref the tab's documents handed out, so a tab that comes back reuses none an agent may
    /// still hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_floor: Option<u32>,
}

mod b64 {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(bytes) => {
                s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
            }
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Vec<u8>>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        // An undecodable state is dropped (the URL fallback still restores the tab), not a parse failure.
        Ok(s.and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok()))
    }
}

impl Session {
    pub fn new(windows: Vec<WindowState>) -> Self {
        Self {
            version: VERSION,
            windows,
        }
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("session serializes")
    }

    /// Parses and validates; drops empty windows and clamps `active`.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let mut s: Session = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if s.version == 0 || s.version > VERSION {
            return Err(format!("unsupported session version {}", s.version));
        }
        s.windows.retain(|w| !w.tabs.is_empty());
        for w in &mut s.windows {
            w.active = w.active.min(w.tabs.len() - 1);
        }
        Ok(s)
    }
}

#[derive(Debug)]
pub enum Loaded {
    Missing,
    Ok(Session),
    /// The file was unreadable or invalid; it was moved to `backup` and the app starts with an empty session.
    Corrupt {
        backup: PathBuf,
        reason: String,
    },
}

/// Reads `<dir>/session.json`. Never fails: a bad file is moved aside (G1-10).
pub fn load(dir: &Path) -> Loaded {
    let path = dir.join(FILE);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Missing,
        Err(e) => return corrupt(dir, &path, e.to_string()),
    };
    match Session::from_json(&bytes) {
        Ok(s) => Loaded::Ok(s),
        Err(reason) => corrupt(dir, &path, reason),
    }
}

fn corrupt(dir: &Path, path: &Path, reason: String) -> Loaded {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = dir.join(format!("session.corrupt-{stamp}.json"));
    let _ = fs::rename(path, &backup);
    Loaded::Corrupt { backup, reason }
}

/// Atomic write: temp file in the same directory → fsync → rename → fsync the directory. A crash at any point
/// leaves either the old or the new file, never a partial one (G1-04). Call off the main thread.
pub fn save(dir: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(dir, FILE, bytes)
}

/// tmp → fsync → rename → fsync the directory (shared by session and bookmarks).
pub fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(dir, name, bytes, false)
}

/// [`write_atomic`] to a file path; `private` makes the file readable by its owner only (0600) from the start.
pub fn write_file(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Err(io::Error::other("no file name"));
    };
    write_atomic_with(dir, name, bytes, private)
}

fn write_atomic_with(dir: &Path, name: &str, bytes: &[u8], private: bool) -> io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut f = options.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, dir.join(name))?;
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample() -> Session {
        Session::new(vec![WindowState {
            active: 1,
            tabs: vec![
                TabState {
                    url: "https://a.test/".into(),
                    title: "A".into(),
                    owner: None,
                    pinned: true,
                    state: Some(vec![0, 1, 2, 255]),
                    ref_floor: Some(1200),
                },
                TabState {
                    url: "https://b.test/".into(),
                    title: "B".into(),
                    owner: None,
                    pinned: false,
                    state: None,
                    ref_floor: None,
                },
            ],
        }])
    }

    #[test]
    fn roundtrip_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &sample().to_json()).unwrap();
        match load(dir.path()) {
            Loaded::Ok(s) => assert_eq!(s, sample()),
            other => panic!("{other:?}"),
        }
        assert!(!dir.path().join("session.json.tmp").exists());
    }

    #[test]
    fn missing_corrupt_and_future_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(load(dir.path()), Loaded::Missing));
        fs::write(dir.path().join(FILE), b"{not json").unwrap();
        let Loaded::Corrupt { backup, .. } = load(dir.path()) else {
            panic!()
        };
        assert!(backup.exists());
        assert!(!dir.path().join(FILE).exists());
        fs::write(dir.path().join(FILE), br#"{"version": 99, "windows": []}"#).unwrap();
        assert!(matches!(load(dir.path()), Loaded::Corrupt { .. }));
    }

    #[test]
    fn interrupted_write_keeps_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &sample().to_json()).unwrap();
        // A crash after writing the temp file but before rename.
        fs::write(
            dir.path().join(format!("{FILE}.tmp")),
            b"{\"version\":1,\"win",
        )
        .unwrap();
        assert!(matches!(load(dir.path()), Loaded::Ok(s) if s == sample()));
    }

    #[test]
    fn invalid_indices_and_state_are_repaired() {
        let json = br#"{"version":1,"windows":[{"active":9,"tabs":[{"url":"u","title":"t","state":"%%%"}]},{"active":0,"tabs":[]}]}"#;
        let s = Session::from_json(json).unwrap();
        assert_eq!(s.windows.len(), 1);
        assert_eq!(s.windows[0].active, 0);
        assert_eq!(s.windows[0].tabs[0].state, None);
    }

    proptest! {
        #[test]
        fn parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = Session::from_json(&bytes);
        }
    }
}

//! Profile directory: an exclusive lock (two instances can't open the same profile), the WebKit data store id, and a
//! manifest with the profile format version. Older profiles are migrated step by step when opened; a profile from a
//! newer Purowser is refused rather than misread.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const LOCK_FILE: &str = "profile.lock";
const STORE_ID_FILE: &str = "datastore.id";
const MANIFEST_FILE: &str = "profile.json";

/// The profile format this build writes. Raise it with a step in [`MIGRATIONS`] when the layout changes.
pub const FORMAT: u32 = 1;

/// `MIGRATIONS[n]` brings a profile from format `n` to `n + 1` (format 0: a profile from before the manifest).
type Migration = fn(&Path) -> io::Result<()>;
const MIGRATIONS: &[Migration] = &[
    // 0 → 1: the manifest itself; nothing else changed.
    |_| Ok(()),
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Manifest {
    format: u32,
}

#[derive(Debug)]
pub enum ProfileError {
    /// The profile is open in another instance.
    Locked(PathBuf),
    /// Written by a newer Purowser (its format is higher than this build's).
    TooNew {
        dir: PathBuf,
        format: u32,
    },
    Io(io::Error),
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Locked(p) => write!(f, "profile is in use by another instance: {}", p.display()),
            Self::TooNew { dir, format } => write!(
                f,
                "profile {} is from a newer Purowser (format {format}; this one reads up to {FORMAT})",
                dir.display()
            ),
            Self::Io(e) => write!(f, "profile error: {e}"),
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<io::Error> for ProfileError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// An open profile. The lock is held while this value lives (and released by the OS if the process dies).
#[derive(Debug)]
pub struct Profile {
    dir: PathBuf,
    store_id: [u8; 16],
    _lock: File,
}

impl Profile {
    /// Creates the directory, takes the lock, and reads or creates the data store id.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, ProfileError> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(ProfileError::Locked(dir)),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        migrate(&dir)?;
        let store_id = load_or_create_store_id(&dir)?;
        Ok(Self {
            dir,
            store_id,
            _lock: lock,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// WebKit data store id (macOS: UUID bytes for `WKWebsiteDataStore(forIdentifier:)`).
    pub fn store_id(&self) -> [u8; 16] {
        self.store_id
    }
}

/// Brings the profile to [`FORMAT`] (under the lock), one step at a time, recording each step.
fn migrate(dir: &Path) -> Result<(), ProfileError> {
    let path = dir.join(MANIFEST_FILE);
    let mut format = match fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice::<Manifest>(&bytes)
                .map_err(|e| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{}: {e}", path.display()),
                    )
                })?
                .format
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    if format > FORMAT {
        return Err(ProfileError::TooNew {
            dir: dir.to_path_buf(),
            format,
        });
    }
    while format < FORMAT {
        MIGRATIONS[format as usize](dir)?;
        format += 1;
        let bytes = serde_json::to_vec(&Manifest { format }).expect("manifest serializes");
        crate::session::write_atomic(dir, MANIFEST_FILE, &bytes)?;
    }
    Ok(())
}

fn load_or_create_store_id(dir: &Path) -> io::Result<[u8; 16]> {
    let path = dir.join(STORE_ID_FILE);
    if let Ok(mut f) = File::open(&path) {
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        if let Some(id) = parse_uuid(s.trim()) {
            return Ok(id);
        }
    }
    let id = random_uuid_v4()?;
    let tmp = dir.join(format!("{STORE_ID_FILE}.tmp"));
    let mut f = File::create(&tmp)?;
    f.write_all(format_uuid(&id).as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, &path)?;
    Ok(id)
}

fn random_uuid_v4() -> io::Result<[u8; 16]> {
    let mut b = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(b)
}

pub fn format_uuid(b: &[u8; 16]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

pub fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || s.len() != 36 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_written_and_newer_profiles_are_refused() {
        let dir = std::env::temp_dir().join(format!("pw-profile-manifest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        drop(Profile::open(&dir).unwrap());
        let m: Manifest =
            serde_json::from_slice(&fs::read(dir.join(MANIFEST_FILE)).unwrap()).unwrap();
        assert_eq!(m.format, FORMAT);
        drop(Profile::open(&dir).unwrap());
        fs::write(
            dir.join(MANIFEST_FILE),
            format!("{{\"format\":{}}}", FORMAT + 1),
        )
        .unwrap();
        assert!(matches!(
            Profile::open(&dir),
            Err(ProfileError::TooNew { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_open_is_rejected_until_first_drops() {
        let dir = tempfile::tempdir().unwrap();
        let p1 = Profile::open(dir.path()).unwrap();
        assert!(matches!(
            Profile::open(dir.path()),
            Err(ProfileError::Locked(_))
        ));
        let id = p1.store_id();
        drop(p1);
        let p2 = Profile::open(dir.path()).unwrap();
        assert_eq!(p2.store_id(), id, "the data store id must persist");
    }

    #[test]
    fn corrupt_store_id_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(STORE_ID_FILE), "corrupt").unwrap();
        let p = Profile::open(dir.path()).unwrap();
        let on_disk = fs::read_to_string(dir.path().join(STORE_ID_FILE)).unwrap();
        assert_eq!(parse_uuid(&on_disk), Some(p.store_id()));
    }

    #[test]
    fn uuid_roundtrip_and_version_bits() {
        let id = random_uuid_v4().unwrap();
        assert_eq!(id[6] >> 4, 4);
        assert_eq!(parse_uuid(&format_uuid(&id)), Some(id));
        assert_eq!(parse_uuid("not-a-uuid"), None);
    }
}

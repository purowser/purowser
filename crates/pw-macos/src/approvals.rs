//! The user's answers to what agents ask (D-42, `pw_core::approvals`): ask, allow or refuse.
//!
//! - The profile's `agent-approvals.json`, written by the browser's settings page and `pw approval`, read
//!   again whenever it changed.
//! - The host's `--approval <name>=<answer>` flags (a daemon's session), which win over the file.
//! - In a browser without windows, where nobody can be asked: `PUROWSER_APPROVAL` (`sends=allow`, several with commas),
//!   for a test that a program starts and can give no flag to. A flag wins over it.
//!
//! No protocol method writes them: agents never change them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use pw_core::approvals::{Answer, Approval, Approvals, FILE, FLAG, parse_flag};

struct Cache {
    profile: PathBuf,
    /// The file as last read, with its modification time then.
    read: Option<(Option<SystemTime>, Approvals)>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub fn open(profile: &Path) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Cache {
        profile: profile.to_path_buf(),
        read: None,
    });
}

/// What the host fixed: `PUROWSER_APPROVAL`, then the `--approval` flags (checked when the arguments were parsed).
fn flags() -> &'static HashMap<Approval, Answer> {
    static FLAGS: OnceLock<HashMap<Approval, Answer>> = OnceLock::new();
    FLAGS.get_or_init(|| {
        let mut out = HashMap::new();
        if crate::app::headless()
            && let Ok(set) = std::env::var("PUROWSER_APPROVAL")
        {
            for one in set.split(',').filter(|one| !one.trim().is_empty()) {
                match parse_flag(one) {
                    Ok((approval, answer)) => _ = out.insert(approval, answer),
                    Err(e) => eprintln!("purowser: PUROWSER_APPROVAL: {e}"),
                }
            }
        }
        let mut args = std::env::args();
        while let Some(a) = args.next() {
            if a == FLAG
                && let Some(Ok((approval, answer))) = args.next().map(|v| parse_flag(&v))
            {
                out.insert(approval, answer);
            }
        }
        out
    })
}

/// The user's file, read again when it changed.
fn file() -> Approvals {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(cache) = guard.as_mut() else {
        return Approvals::default();
    };
    let path = cache.profile.join(FILE);
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if cache.read.as_ref().is_none_or(|(t, _)| *t != mtime) {
        let read = std::fs::read(&path)
            .map(|b| Approvals::from_json(&b))
            .unwrap_or_default();
        cache.read = Some((mtime, read));
    }
    cache
        .read
        .as_ref()
        .map(|(_, a)| a.clone())
        .unwrap_or_default()
}

/// The answer to `a`: the host's flag, else the user's file, else its default.
pub fn answer(a: Approval) -> Answer {
    flags().get(&a).copied().unwrap_or_else(|| file().get(a))
}

/// Whether the host's flag fixes `a`: the browser's window shows it, and can't change it.
pub fn fixed(a: Approval) -> bool {
    flags().contains_key(&a)
}

/// Sets the user's answer to `a` (`None`: back to the default), from the browser's window: the file is rewritten under
/// its lock, read again first (`pw approval` may write it too).
pub fn set(a: Approval, answer: Option<Answer>) -> Result<(), String> {
    let profile = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|c| c.profile.clone())
        .ok_or("no profile")?;
    pw_core::sealed::rewrite(&profile.join(FILE), |now| {
        let mut all = match now {
            Some(bytes) => Approvals::parse(bytes)?,
            None => Approvals::default(),
        };
        all.set(a, answer);
        Ok(Some(all.to_json()))
    })
}

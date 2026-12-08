//! What each site's scripts took to react to a press, kept across launches so a site keeps the shorter wait for a
//! first sign it earned: the last first signs per site (`scheme://host[:port]`), in milliseconds, in
//! `site-waits.json`. It names sites an agent pressed on, so it goes with the history.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "site-waits.json";
/// First signs kept per site.
pub const PER_SITE: usize = 20;
/// Sites kept.
pub const SITES: usize = 1000;
/// The longest first sign taken from the file.
pub const MAX_SIGN_MS: u64 = 60_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteWaits {
    pub sites: BTreeMap<String, Vec<u64>>,
}

impl SiteWaits {
    /// What `dir` holds, bounded; nothing when the file is missing or unreadable.
    pub fn load(dir: &Path) -> Self {
        let mut w: Self = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for signs in w.sites.values_mut() {
            if signs.len() > PER_SITE {
                signs.drain(..signs.len() - PER_SITE);
            }
            // A first sign is a few hundred milliseconds; anything past a minute is a damaged file.
            signs.retain(|&ms| ms <= MAX_SIGN_MS);
        }
        w.sites.retain(|_, signs| !signs.is_empty());
        if w.sites.len() > SITES {
            w.sites.clear();
        }
        w
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("site waits serialize")
    }

    pub fn save_bytes(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_waits_come_back_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = SiteWaits::default();
        w.sites
            .insert("https://a.example".into(), (0..30).collect::<Vec<u64>>());
        w.sites.insert("https://b.example".into(), vec![]);
        w.sites.insert("https://c.example".into(), vec![u64::MAX]);
        SiteWaits::save_bytes(dir.path(), &w.to_json()).unwrap();
        let back = SiteWaits::load(dir.path());
        assert_eq!(back.sites.keys().collect::<Vec<_>>(), ["https://a.example"]);
        assert_eq!(
            back.sites["https://a.example"],
            (10..30).collect::<Vec<u64>>()
        );
    }

    #[test]
    fn a_missing_or_broken_file_is_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(SiteWaits::load(dir.path()), SiteWaits::default());
        std::fs::write(dir.path().join(FILE), b"{not json").unwrap();
        assert_eq!(SiteWaits::load(dir.path()), SiteWaits::default());
    }
}

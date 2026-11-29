//! The user's saved passwords: which (site, username) pairs exist, when they were saved and last
//! used, and the sites never to offer saving on. All of that is plain text, so lists and menus never need the key. The
//! password is a field of its record, sealed with the profile's key ([`crate::sealed`]): never in plain text.

use serde::{Deserialize, Serialize};

use crate::sealed::Sealed;

pub const FILE: &str = "passwords.json";
/// 2: the password sealed in its record (1 kept it in a Keychain item of its own).
const VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub site: String,
    pub username: String,
    /// Seconds since the Unix epoch.
    pub saved: u64,
    pub used: Option<u64>,
    /// The password, sealed: only the store opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Sealed>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    saved: Vec<Saved>,
    /// Sites where the user chose "Never for This Site".
    #[serde(default)]
    never: Vec<String>,
}

impl Index {
    /// The index a file holds; a damaged file reads as empty (for reading only: see [`Index::parse`]).
    pub fn from_json(bytes: &[u8]) -> Self {
        Self::parse(bytes).unwrap_or_default()
    }

    /// The index a file holds, or why it can't be read. A write never replaces a file this refuses: it may hold sealed
    /// passwords.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes)
            .map_err(|e| format!("{FILE} is damaged ({e}); it is kept as it is"))
    }

    pub fn to_json(&self) -> Vec<u8> {
        let mut v = self.clone();
        v.version = VERSION;
        serde_json::to_vec_pretty(&v).expect("serializes")
    }

    pub fn all(&self) -> &[Saved] {
        &self.saved
    }

    /// The usernames saved for `site`, the last used first.
    pub fn for_site(&self, site: &str) -> Vec<&Saved> {
        let mut list: Vec<&Saved> = self.saved.iter().filter(|s| s.site == site).collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.used.unwrap_or(s.saved)));
        list
    }

    pub fn has(&self, site: &str, username: &str) -> bool {
        self.saved
            .iter()
            .any(|s| s.site == site && s.username == username)
    }

    /// Records a saved pair (or keeps it, with the new time). The sealed password is set with [`Index::set_sealed`].
    pub fn save(&mut self, site: &str, username: &str, now: u64) {
        if let Some(s) = self
            .saved
            .iter_mut()
            .find(|s| s.site == site && s.username == username)
        {
            s.saved = now;
            return;
        }
        self.saved.push(Saved {
            site: site.to_string(),
            username: username.to_string(),
            saved: now,
            used: None,
            sealed: None,
        });
        self.never.retain(|n| n != site);
    }

    /// Sets the sealed password of a saved pair.
    pub fn set_sealed(&mut self, site: &str, username: &str, sealed: Sealed) {
        if let Some(s) = self
            .saved
            .iter_mut()
            .find(|s| s.site == site && s.username == username)
        {
            s.sealed = Some(sealed);
        }
    }

    /// The sealed password of a saved pair.
    pub fn sealed(&self, site: &str, username: &str) -> Option<&Sealed> {
        self.saved
            .iter()
            .find(|s| s.site == site && s.username == username)
            .and_then(|s| s.sealed.as_ref())
    }

    pub fn remove(&mut self, site: &str, username: &str) -> bool {
        let before = self.saved.len();
        self.saved
            .retain(|s| !(s.site == site && s.username == username));
        self.saved.len() != before
    }

    pub fn used(&mut self, site: &str, username: &str, now: u64) {
        if let Some(s) = self
            .saved
            .iter_mut()
            .find(|s| s.site == site && s.username == username)
        {
            s.used = Some(now);
        }
    }

    pub fn never(&self, site: &str) -> bool {
        self.never.iter().any(|n| n == site)
    }

    pub fn set_never(&mut self, site: &str) {
        if !self.never(site) {
            self.never.push(site.to_string());
        }
    }

    /// Search for the passwords window: every word in the site or the username.
    pub fn search(&self, query: &str) -> Vec<&Saved> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut list: Vec<&Saved> = self
            .saved
            .iter()
            .filter(|s| {
                let (site, user) = (s.site.to_lowercase(), s.username.to_lowercase());
                words.iter().all(|w| site.contains(w) || user.contains(w))
            })
            .collect();
        list.sort_by(|a, b| a.site.cmp(&b.site).then(a.username.cmp(&b.username)));
        list
    }
}

/// Whether a page at `url` may have its sign-ins saved or filled: https, or a local address over http.
pub fn secure_page(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_use_remove_and_never() {
        let mut i = Index::default();
        i.set_never("a.test");
        i.save("a.test", "ann", 10);
        assert!(!i.never("a.test"), "saving clears never");
        i.save("a.test", "bob", 20);
        i.save("b.test", "ann", 30);
        i.save("a.test", "ann", 40);
        assert_eq!(i.all().len(), 3, "no duplicates");
        i.used("a.test", "bob", 50);
        let users: Vec<&str> = i
            .for_site("a.test")
            .iter()
            .map(|s| s.username.as_str())
            .collect();
        assert_eq!(users, ["bob", "ann"], "the last used first");
        assert!(i.remove("a.test", "bob"));
        assert!(!i.has("a.test", "bob"));
        i.set_never("c.test");
        let back = Index::from_json(&i.to_json());
        assert_eq!(back.all().len(), 2);
        assert!(back.never("c.test"));
        assert_eq!(i.search("ANN b.").len(), 1);
    }

    #[test]
    fn secure_pages() {
        assert!(secure_page("https://example.com/login"));
        assert!(secure_page("http://localhost:8080/"));
        assert!(secure_page("http://127.0.0.1:5000/login"));
        assert!(!secure_page("http://example.com/login"));
        assert!(!secure_page("http://localhost.evil.test/"));
        assert!(!secure_page("file:///etc/passwd"));
    }

    #[test]
    fn a_damaged_file_is_an_empty_index_but_never_rewritten() {
        assert!(Index::from_json(b"nonsense").all().is_empty());
        assert!(Index::parse(b"nonsense").is_err());
    }

    #[test]
    fn the_sealed_password_stays_with_its_record() {
        let mut i = Index::default();
        i.save("a.test", "ann", 10);
        assert!(i.sealed("a.test", "ann").is_none());
        let s = Sealed {
            nonce: "n".into(),
            data: "d".into(),
        };
        i.set_sealed("a.test", "ann", s.clone());
        i.save("a.test", "ann", 20);
        let back = Index::from_json(&i.to_json());
        assert_eq!(
            back.sealed("a.test", "ann"),
            Some(&s),
            "kept when saved again"
        );
        assert!(
            String::from_utf8(i.to_json())
                .unwrap()
                .contains("\"version\": 2")
        );
    }
}

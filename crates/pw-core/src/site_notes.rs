//! The user's own notes per site: any number of notes per host, each with a title, tags and content,
//! shown from the address bar. Private to the user: never sent to agents. Persisted as versioned JSON (same
//! atomic write as the session).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "site-notes.json";
const VERSION: u32 = 2;
/// A note without a title is titled with this many characters of its content's first line.
pub const AUTO_TITLE_CHARS: usize = 40;
pub const MAX_CONTENT: usize = 20_000;
pub const MAX_TITLE: usize = 120;
pub const MAX_TAGS: usize = 10;
pub const MAX_TAG: usize = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    /// The title was derived from the content (and follows it while the user doesn't set one).
    #[serde(default)]
    pub title_auto: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    pub content: String,
    /// Unix milliseconds.
    pub created: u64,
    pub updated: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    next: u64,
    #[serde(default)]
    notes: BTreeMap<String, Vec<Note>>,
}

/// Version 1: one plain text per site.
#[derive(Deserialize)]
struct StoredV1 {
    notes: BTreeMap<String, String>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SiteNotes {
    next: u64,
    by_site: BTreeMap<String, Vec<Note>>,
}

/// The site a URL belongs to: its host without a leading `www.`, lowercased. `None` for non-web URLs.
pub fn site_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?.split('@').next_back()?;
    let host = host
        .rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(host, |(h, _)| h);
    let host = host
        .strip_prefix("www.")
        .unwrap_or(host)
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether two hosts belong to one site: the same registrable domain, as far as a rule of thumb tells without the
/// public suffix list (`api.example.com` and `www.example.com`; `a.example.co.uk` and `example.co.uk`). Used to
/// tell a page's own data requests from others' (ads, trackers), where a wrong guess costs a note, not a result.
pub fn same_site(a: &str, b: &str) -> bool {
    fn registrable(host: &str) -> String {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if host.parse::<std::net::IpAddr>().is_ok() {
            return host;
        }
        let parts: Vec<&str> = host.split('.').collect();
        // `example.co.uk`, `example.com.tr`: a two-letter country under a generic second level.
        let generic = ["co", "com", "org", "net", "gov", "edu", "ac"];
        let keep = match parts.as_slice() {
            [.., second, top] if top.len() == 2 && generic.contains(second) => 3,
            _ => 2,
        };
        parts[parts.len().saturating_sub(keep)..].join(".")
    }
    !a.is_empty() && registrable(a) == registrable(b)
}

/// The title for a note without one: the first non-empty line of the content, cut at `AUTO_TITLE_CHARS`.
pub fn auto_title(content: &str) -> String {
    let line = content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut title: String = line.chars().take(AUTO_TITLE_CHARS).collect();
    if line.chars().count() > AUTO_TITLE_CHARS {
        title = title.trim_end().to_string();
        title.push('…');
    }
    title
}

/// Tags from user input (`"work, #Login  later"`): lowercased, without `#`, deduplicated, length-limited.
pub fn parse_tags(input: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for raw in input.split([',', ' ', '\n']) {
        let tag: String = raw
            .trim()
            .trim_start_matches('#')
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TAG)
            .collect();
        if !tag.is_empty() && !tags.contains(&tag) && tags.len() < MAX_TAGS {
            tags.push(tag);
        }
    }
    tags
}

impl SiteNotes {
    /// A site's notes, most recently updated first.
    pub fn notes(&self, site: &str) -> Vec<&Note> {
        let mut v: Vec<&Note> = self
            .by_site
            .get(site)
            .map(|n| n.iter().collect())
            .unwrap_or_default();
        v.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.id.cmp(&a.id)));
        v
    }

    pub fn has_notes(&self, site: &str) -> bool {
        self.by_site.get(site).is_some_and(|n| !n.is_empty())
    }

    pub fn get(&self, site: &str, id: u64) -> Option<&Note> {
        self.by_site.get(site)?.iter().find(|n| n.id == id)
    }

    /// Adds a note; `None` when title and content are both empty. An empty title is derived from the content.
    pub fn add(
        &mut self,
        site: &str,
        title: &str,
        tags: Vec<String>,
        content: &str,
        now: u64,
    ) -> Option<u64> {
        let (title, title_auto, content) = normalize(title, content)?;
        self.next += 1;
        let note = Note {
            id: self.next,
            title,
            title_auto,
            tags,
            content,
            created: now,
            updated: now,
        };
        self.by_site.entry(site.to_owned()).or_default().push(note);
        Some(self.next)
    }

    /// Updates a note; emptying both title and content deletes it. Returns whether anything changed.
    pub fn update(
        &mut self,
        site: &str,
        id: u64,
        title: &str,
        tags: Vec<String>,
        content: &str,
        now: u64,
    ) -> bool {
        let Some(list) = self.by_site.get_mut(site) else {
            return false;
        };
        let Some(i) = list.iter().position(|n| n.id == id) else {
            return false;
        };
        let Some((title, title_auto, content)) = normalize(title, content) else {
            return self.delete(site, id);
        };
        let n = &mut list[i];
        if n.title == title && n.tags == tags && n.content == content {
            return false;
        }
        (n.title, n.title_auto, n.tags, n.content, n.updated) =
            (title, title_auto, tags, content, now);
        true
    }

    pub fn delete(&mut self, site: &str, id: u64) -> bool {
        let Some(list) = self.by_site.get_mut(site) else {
            return false;
        };
        let before = list.len();
        list.retain(|n| n.id != id);
        let removed = list.len() != before;
        if list.is_empty() {
            self.by_site.remove(site);
        }
        removed
    }

    pub fn len(&self) -> usize {
        self.by_site.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.by_site.is_empty()
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(&Stored {
            version: VERSION,
            next: self.next,
            notes: self.by_site.clone(),
        })
        .expect("serializes")
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        #[derive(Deserialize)]
        struct Probe {
            #[serde(default)]
            version: u32,
        }
        if serde_json::from_slice::<Probe>(bytes)?.version < 2 {
            // Version 1 → one note per site, titled from its text.
            let old: StoredV1 = serde_json::from_slice(bytes)?;
            let mut notes = SiteNotes::default();
            for (site, text) in old.notes {
                notes.add(&site, "", Vec::new(), &text, 0);
            }
            return Ok(notes);
        }
        let stored: Stored = serde_json::from_slice(bytes)?;
        let next = stored
            .notes
            .values()
            .flatten()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            .max(stored.next);
        Ok(Self {
            next,
            by_site: stored.notes,
        })
    }

    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => Self::from_json(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, dir.join("site-notes.corrupt.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save_bytes(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, bytes)
    }
}

/// Limits and the title rule; `None` if there is nothing to keep.
fn normalize(title: &str, content: &str) -> Option<(String, bool, String)> {
    let content: String = content.chars().take(MAX_CONTENT).collect();
    let title: String = title.trim().chars().take(MAX_TITLE).collect();
    if title.is_empty() && content.trim().is_empty() {
        return None;
    }
    if title.is_empty() {
        Some((auto_title(&content), true, content))
    } else {
        Some((title, false, content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_of_one_site() {
        assert!(same_site("api.example.com", "www.example.com"));
        assert!(same_site("Example.com.", "cdn.assets.example.com"));
        assert!(same_site("a.example.co.uk", "example.co.uk"));
        assert!(same_site("127.0.0.1", "127.0.0.1"));
        assert!(same_site("localhost", "localhost"));
        assert!(!same_site("example.co.uk", "other.co.uk"));
        assert!(!same_site("example.com", "example.org"));
        assert!(!same_site("tracker.net", "www.example.com"));
        assert!(!same_site("127.0.0.1", "127.0.0.2"));
        assert!(!same_site("", ""));
    }

    #[test]
    fn sites() {
        assert_eq!(
            site_of("https://www.Example.com:8443/a?b#c").as_deref(),
            Some("example.com")
        );
        assert_eq!(site_of("http://user@docs.rs/x").as_deref(), Some("docs.rs"));
        assert_eq!(site_of("about:blank"), None);
        assert_eq!(site_of("file:///tmp/a"), None);
    }

    #[test]
    fn titles_from_content() {
        assert_eq!(
            auto_title("\n  Use the staging login\nsecond line"),
            "Use the staging login"
        );
        let long = "a".repeat(60);
        assert_eq!(
            auto_title(&long),
            format!("{}…", "a".repeat(AUTO_TITLE_CHARS))
        );
        let mut n = SiteNotes::default();
        let id = n
            .add("x.com", "", vec![], "First line here\nmore", 1)
            .unwrap();
        assert_eq!(n.get("x.com", id).unwrap().title, "First line here");
        // An auto title follows the content; a typed one stays.
        n.update("x.com", id, "", vec![], "Changed first line", 2);
        assert_eq!(n.get("x.com", id).unwrap().title, "Changed first line");
        n.update("x.com", id, "My title", vec![], "Changed again", 3);
        assert_eq!(n.get("x.com", id).unwrap().title, "My title");
        assert!(!n.get("x.com", id).unwrap().title_auto);
    }

    #[test]
    fn tags() {
        assert_eq!(
            parse_tags("Work, #login  work\nLater"),
            ["work", "login", "later"]
        );
        assert_eq!(
            parse_tags(
                &(0..20)
                    .map(|i| format!("t{i}"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
            .len(),
            MAX_TAGS
        );
    }

    #[test]
    fn notes_per_site_and_round_trip() {
        let mut n = SiteNotes::default();
        assert_eq!(
            n.add("x.com", " ", vec![], "  \n", 1),
            None,
            "nothing to keep"
        );
        let a = n.add("x.com", "A", parse_tags("one"), "alpha", 1).unwrap();
        let b = n.add("x.com", "", vec![], "beta text", 2).unwrap();
        n.add("y.com", "C", vec![], "", 3).unwrap();
        assert_eq!(
            n.notes("x.com").iter().map(|n| n.id).collect::<Vec<_>>(),
            [b, a],
            "newest first"
        );
        assert_eq!(n.len(), 3);
        let back = SiteNotes::from_json(&n.to_json()).unwrap();
        assert_eq!(back, n);
        assert!(
            n.update("x.com", b, "", vec![], "", 4),
            "emptying a note deletes it"
        );
        assert!(n.get("x.com", b).is_none());
        assert!(n.delete("x.com", a));
        assert!(!n.has_notes("x.com"));
    }

    #[test]
    fn migrates_version_1() {
        let v1 = br#"{"version":1,"notes":{"example.com":"Remember the coupon\nCODE10"}}"#;
        let n = SiteNotes::from_json(v1).unwrap();
        let notes = n.notes("example.com");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Remember the coupon");
        assert!(notes[0].content.contains("CODE10"));
    }
}

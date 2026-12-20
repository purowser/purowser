//! Browsing history for address bar suggestions: one entry per URL with title, visit count, and last visit.
//! Only human tabs record history. Persisted as versioned JSON (same atomic write as the session).

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "history.json";
const VERSION: u32 = 1;
/// Oldest / least visited entries are dropped beyond this.
const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Seconds since the Unix epoch.
    pub last_visit: u64,
    /// The import that added this page, while the user hasn't visited it since (an older build skips the field).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    entries: Vec<Entry>,
}

#[derive(Debug, Default, Clone)]
pub struct History {
    entries: HashMap<String, Entry>,
}

/// URL without scheme and leading `www.`, lowercased — what users type.
fn bare(url: &str) -> String {
    let s = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    s.strip_prefix("www.").unwrap_or(s).to_lowercase()
}

impl History {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records a visit. Only web pages are kept; title updates without a new visit use `set_title`.
    pub fn record(&mut self, url: &str, title: &str, now: u64) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let e = self
            .entries
            .entry(url.to_string())
            .or_insert_with(|| Entry {
                url: url.to_string(),
                title: String::new(),
                visits: 0,
                last_visit: now,
                import: None,
            });
        // Visited by the user: an undone import leaves it.
        e.import = None;
        e.visits = e.visits.saturating_add(1);
        e.last_visit = now;
        if !title.is_empty() {
            e.title = title.to_string();
        }
        if self.entries.len() > MAX_ENTRIES {
            self.prune(now);
        }
    }

    /// Pages another browser visited. A page here already keeps the larger of the two visit counts and the later
    /// visit (and takes the title it lacked); a new one is added only while the history has room, the latest visited
    /// first, so an import never pushes the user's own pages out, and is marked with `import`. Only web addresses.
    /// How many were new.
    pub fn import(&mut self, pages: &[crate::import::Visited], import: u64) -> usize {
        fn merge(e: &mut Entry, p: &crate::import::Visited) {
            e.visits = e.visits.max(p.visits.max(1));
            e.last_visit = e.last_visit.max(p.last_visit);
            if e.title.is_empty() && !p.title.is_empty() {
                e.title = p.title.clone();
            }
        }
        let mut new: Vec<&crate::import::Visited> = Vec::new();
        for p in pages {
            if !(p.url.starts_with("http://") || p.url.starts_with("https://")) {
                continue;
            }
            match self.entries.get_mut(&p.url) {
                Some(e) => merge(e, p),
                None => new.push(p),
            }
        }
        // The room left goes to what was visited last.
        new.sort_by_key(|p| std::cmp::Reverse(p.last_visit));
        let mut added = 0;
        for p in new {
            if let Some(e) = self.entries.get_mut(&p.url) {
                // The same page twice in what was read.
                merge(e, p);
                continue;
            }
            if self.entries.len() >= MAX_ENTRIES {
                continue;
            }
            self.entries.insert(
                p.url.clone(),
                Entry {
                    url: p.url.clone(),
                    title: p.title.clone(),
                    visits: p.visits.max(1),
                    last_visit: p.last_visit,
                    import: Some(import),
                },
            );
            added += 1;
        }
        added
    }

    /// Takes away the pages the import `import` added and the user hasn't visited since. How many went.
    pub fn undo_import(&mut self, import: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, e| e.import != Some(import));
        before - self.entries.len()
    }

    /// Whether the import `import` still has pages to take away.
    pub fn has_import(&self, import: u64) -> bool {
        self.entries.values().any(|e| e.import == Some(import))
    }

    /// The title recorded for `url`, if it was visited.
    pub fn title_of(&self, url: &str) -> Option<&str> {
        self.entries.get(url).map(|e| e.title.as_str())
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(e) = self.entries.get_mut(url)
            && !title.is_empty()
        {
            e.title = title.to_string();
        }
    }

    fn score(e: &Entry, now: u64) -> f64 {
        // Frecency: visits weighted by recency (half-life ~ 1 week).
        let age_days = now.saturating_sub(e.last_visit) as f64 / 86_400.0;
        (1.0 + e.visits as f64).ln() * 0.5f64.powf(age_days / 7.0)
    }

    fn prune(&mut self, now: u64) {
        let mut all: Vec<Entry> = self.entries.drain().map(|(_, e)| e).collect();
        all.sort_by(|a, b| Self::score(b, now).total_cmp(&Self::score(a, now)));
        all.truncate(MAX_ENTRIES * 9 / 10);
        self.entries = all.into_iter().map(|e| (e.url.clone(), e)).collect();
    }

    /// Suggestions for what the user typed: URL prefix matches (ignoring scheme / `www.`) first, then substring
    /// matches in the URL or title; each group by frecency.
    pub fn suggest(&self, query: &str, limit: usize, now: u64) -> Vec<Entry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let q_bare = bare(&q);
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut ranked: Vec<(u8, f64, &Entry)> = self
            .entries
            .values()
            .filter_map(|e| {
                let u = bare(&e.url);
                let t = e.title.to_lowercase();
                let tier = if u.starts_with(&q_bare) {
                    0
                } else if words.iter().all(|w| u.contains(w) || t.contains(w)) {
                    1
                } else {
                    return None;
                };
                Some((tier, Self::score(e, now), e))
            })
            .collect();
        ranked.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(b.1.total_cmp(&a.1))
                .then(a.2.url.cmp(&b.2.url))
        });
        ranked
            .into_iter()
            .take(limit)
            .map(|(_, _, e)| e.clone())
            .collect()
    }

    /// The history list (Show All History): the entries whose title or address holds every word of `query` (all when
    /// it is empty), the latest visit first, at most `limit`.
    pub fn recent(&self, query: &str, limit: usize) -> Vec<Entry> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut list: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| {
                let (u, t) = (e.url.to_lowercase(), e.title.to_lowercase());
                words.iter().all(|w| u.contains(w) || t.contains(w))
            })
            .collect();
        list.sort_by(|a, b| b.last_visit.cmp(&a.last_visit).then(a.url.cmp(&b.url)));
        list.into_iter().take(limit).cloned().collect()
    }

    /// Forgets everything (Clear History).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Forgets one page (its address as recorded): it no longer comes up in suggestions or top sites. Whether it was
    /// there.
    pub fn remove(&mut self, url: &str) -> bool {
        self.entries.remove(url).is_some()
    }

    /// Forgets the pages last visited at or after `since` (seconds since the Unix epoch): Clear Browsing Data for the
    /// last hour or today.
    pub fn remove_since(&mut self, since: u64) {
        self.entries.retain(|_, e| e.last_visit < since);
    }

    /// The sites visited most (new tab page): one entry per host (its most visited page), hosts ranked by their
    /// visits weighted by recency; only hosts visited at least twice.
    pub fn top_sites(&self, limit: usize, now: u64) -> Vec<Entry> {
        let mut hosts: std::collections::HashMap<String, (f64, u32, &Entry)> =
            std::collections::HashMap::new();
        for e in self.entries.values() {
            let host = bare(&e.url)
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .to_string();
            if host.is_empty() {
                continue;
            }
            let slot = hosts.entry(host).or_insert((0.0, 0, e));
            slot.0 += Self::score(e, now);
            slot.1 += e.visits;
            if e.visits > slot.2.visits {
                slot.2 = e;
            }
        }
        let mut ranked: Vec<(f64, &Entry)> = hosts
            .into_values()
            .filter(|(_, visits, _)| *visits >= 2)
            .map(|(score, _, e)| (score, e))
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.url.cmp(&b.1.url)));
        ranked
            .into_iter()
            .take(limit)
            .map(|(_, e)| e.clone())
            .collect()
    }

    pub fn to_json(&self) -> Vec<u8> {
        let mut entries: Vec<Entry> = self.entries.values().cloned().collect();
        entries.sort_by(|a, b| a.url.cmp(&b.url));
        serde_json::to_vec(&Stored {
            version: VERSION,
            entries,
        })
        .expect("serializes")
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let s: Stored = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if s.version == 0 || s.version > VERSION {
            return Err(format!("unsupported history version {}", s.version));
        }
        Ok(Self {
            entries: s
                .entries
                .into_iter()
                .filter(|e| !e.url.is_empty())
                .map(|e| (e.url.clone(), e))
                .collect(),
        })
    }

    /// A corrupt file is moved aside; never fails.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => Self::from_json(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, dir.join("history.corrupt.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Atomic write (call off the main thread).
    pub fn save_bytes(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, bytes)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn recent_lists_latest_first_and_filters() {
        let mut h = History::default();
        h.record("https://a.example/one", "Apple pie", 100);
        h.record("https://b.example/two", "Banana bread", 300);
        h.record("https://c.example/apple", "Cherry", 200);
        let all: Vec<String> = h.recent("", 10).into_iter().map(|e| e.url).collect();
        assert_eq!(
            all,
            [
                "https://b.example/two",
                "https://c.example/apple",
                "https://a.example/one"
            ]
        );
        let apple: Vec<String> = h.recent("APPLE", 10).into_iter().map(|e| e.title).collect();
        assert_eq!(apple, ["Cherry", "Apple pie"], "title or address");
        assert_eq!(h.recent("", 1).len(), 1);
        assert!(h.recent("apple banana", 10).is_empty(), "every word");
        h.remove_since(200);
        let left: Vec<String> = h.recent("", 10).into_iter().map(|e| e.title).collect();
        assert_eq!(left, ["Apple pie"], "visited before 200 stays");
        h.clear();
        assert!(h.is_empty());
    }
    #[test]
    fn one_page_is_forgotten_everywhere() {
        let mut h = History::default();
        for _ in 0..3 {
            h.record("https://news.example/story", "Story", 1_000);
        }
        h.record("https://news.example/other", "Other", 1_000);
        h.record("https://news.example/other", "Other", 1_000);
        assert!(h.remove("https://news.example/story"));
        assert!(!h.remove("https://news.example/story"), "only once");
        assert!(h.recent("story", 10).is_empty());
        assert!(
            h.suggest("news.example/st", 10, 1_000).is_empty(),
            "not suggested"
        );
        assert!(
            h.top_sites(10, 1_000)
                .iter()
                .all(|e| e.url != "https://news.example/story"),
            "not a top site"
        );
        let back = History::from_json(&h.to_json()).unwrap();
        assert_eq!(back.len(), 1, "saved without it");
        assert!(back.title_of("https://news.example/story").is_none());
    }
    #[test]
    fn top_sites_rank_hosts() {
        let mut h = History::default();
        for _ in 0..3 {
            h.record("https://www.example.com/a", "A", 1_000);
        }
        h.record("https://example.com/b", "B", 1_000);
        h.record("https://other.test/", "Other", 1_000);
        h.record("https://other.test/", "Other", 1_000);
        h.record("https://once.test/", "Once", 1_000);
        let top: Vec<String> = h.top_sites(8, 1_000).into_iter().map(|e| e.url).collect();
        assert_eq!(
            top,
            vec!["https://www.example.com/a", "https://other.test/"]
        );
    }

    use super::*;

    fn visited(url: &str, visits: u32, last_visit: u64) -> crate::import::Visited {
        crate::import::Visited {
            url: url.to_string(),
            title: String::new(),
            visits,
            last_visit,
        }
    }

    /// An import into a full history adds nothing and keeps every page of the user's; a page the user has gets the
    /// larger visit count, the later visit and the title it lacked.
    #[test]
    fn an_import_never_pushes_the_users_pages_out() {
        let mut h = History::default();
        for i in 0..MAX_ENTRIES {
            h.record(&format!("https://mine.test/{i}"), "", 1_000 + i as u64);
        }
        let mut known = visited("https://mine.test/7", 40, 5_000_000);
        known.title = "Seven".into();
        let pages = [
            visited("https://elsewhere.test/a", 99, 9_000_000),
            known,
            visited("https://elsewhere.test/b", 1, 9_000_001),
        ];
        assert_eq!(h.import(&pages, 1), 0);
        assert_eq!(h.len(), MAX_ENTRIES);
        assert!(
            (0..MAX_ENTRIES).all(|i| h.entries.contains_key(&format!("https://mine.test/{i}")))
        );
        let e = &h.entries["https://mine.test/7"];
        assert_eq!(
            (e.visits, e.last_visit, e.title.as_str()),
            (40, 5_000_000, "Seven")
        );
    }

    /// The room left goes to the pages visited last; only web addresses, and a page read twice counts once.
    #[test]
    fn an_import_fills_the_room_left_latest_first() {
        let mut h = History::default();
        for i in 0..MAX_ENTRIES - 2 {
            h.record(&format!("https://mine.test/{i}"), "", 1_000);
        }
        let pages = [
            visited("https://elsewhere.test/old", 1, 100),
            visited("https://elsewhere.test/new", 1, 300),
            visited("file:///etc/hosts", 1, 999),
            visited("https://elsewhere.test/middle", 2, 200),
            visited("https://elsewhere.test/new", 5, 250),
        ];
        assert_eq!(h.import(&pages, 1), 2);
        assert_eq!(h.len(), MAX_ENTRIES);
        assert!(!h.entries.contains_key("https://elsewhere.test/old"));
        assert!(!h.entries.contains_key("file:///etc/hosts"));
        assert_eq!(h.entries["https://elsewhere.test/new"].visits, 5);
        assert_eq!(h.entries["https://elsewhere.test/new"].last_visit, 300);
        assert!(h.entries.contains_key("https://elsewhere.test/middle"));
    }

    const DAY: u64 = 86_400;

    #[test]
    fn prefix_matches_ignore_scheme_and_www_and_rank_by_frecency() {
        let mut h = History::default();
        let now = 100 * DAY;
        for _ in 0..5 {
            h.record("https://github.com/rust-lang/rust", "Rust", now);
        }
        h.record("https://www.github.com/", "GitHub", now);
        h.record("https://gist.github.com/", "Gists", now);
        h.record("https://example.com/github-tips", "Tips", now);
        let s = h.suggest("git", 10, now);
        let urls: Vec<&str> = s.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(
            urls[0], "https://github.com/rust-lang/rust",
            "most visited prefix match first"
        );
        assert_eq!(
            urls[1], "https://www.github.com/",
            "www. is ignored for prefix matching"
        );
        // "gist" contains "git" but doesn't start with it: substring tier, after all prefix matches.
        let mut rest = urls[2..].to_vec();
        rest.sort();
        assert_eq!(
            rest,
            [
                "https://example.com/github-tips",
                "https://gist.github.com/"
            ]
        );
    }

    #[test]
    fn title_words_and_recency() {
        let mut h = History::default();
        h.record("https://a.test/1", "Rust async book", 0);
        h.record("https://b.test/2", "Rust async talk", 30 * DAY);
        let s = h.suggest("async rust", 10, 30 * DAY);
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[0].url, "https://b.test/2",
            "recent wins with equal visits"
        );
        assert!(h.suggest("python", 10, 0).is_empty());
        assert!(h.suggest("   ", 10, 0).is_empty());
    }

    #[test]
    fn only_web_pages_roundtrip_and_cap() {
        let mut h = History::default();
        h.record("about:blank", "x", 0);
        h.record("data:text/html,x", "x", 0);
        assert!(h.is_empty());
        for i in 0..(MAX_ENTRIES + 10) {
            h.record(&format!("https://s.test/{i}"), "", i as u64);
        }
        assert!(h.len() <= MAX_ENTRIES);
        let back = History::from_json(&h.to_json()).unwrap();
        assert_eq!(back.len(), h.len());
        assert!(History::from_json(b"{oops").is_err());
    }

    /// An undo takes away the pages that import added and the user hasn't visited since; pages that were here
    /// before stay, and so do another import's.
    #[test]
    fn an_import_can_be_undone_but_not_what_was_visited_since() {
        let mut h = History::default();
        h.record("https://mine.test/", "Mine", 1_000);
        let pages = [
            visited("https://mine.test/", 5, 900),
            visited("https://a.test/", 1, 800),
            visited("https://b.test/", 1, 700),
        ];
        assert_eq!(h.import(&pages, 1), 2);
        assert_eq!(h.import(&[visited("https://c.test/", 1, 600)], 2), 1);
        h.record("https://b.test/", "B", 2_000);
        assert!(h.has_import(1));
        assert_eq!(h.undo_import(1), 1);
        assert!(!h.has_import(1));
        let mut left: Vec<&str> = h.entries.keys().map(String::as_str).collect();
        left.sort();
        assert_eq!(
            left,
            ["https://b.test/", "https://c.test/", "https://mine.test/"]
        );
    }
}

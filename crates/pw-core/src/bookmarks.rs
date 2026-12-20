//! Bookmarks: an ordered list persisted as versioned JSON with the same atomic write as the session. Each bookmark
//! is on the bookmarks bar or among the other bookmarks (`Place`), and one an import brought keeps that import's
//! mark until the user changes it, so the import can be undone. Both are fields an older build skips when it reads
//! the file (it sees every bookmark on the bar), so the format's version stays.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const FILE: &str = "bookmarks.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Place::is_bar")]
    pub place: Place,
    /// The import that added it (its id), while the user hasn't changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<u64>,
}

/// Where a bookmark is shown: on the bookmarks bar, or among the other bookmarks (the bar's menu at its end).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[default]
    Bar,
    Other,
}

impl Place {
    fn is_bar(&self) -> bool {
        *self == Place::Bar
    }
}

/// A bookmark an import brings: its address, title, and whether it was on the other browser's bar.
pub struct Imported<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub bar: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bookmarks {
    version: u32,
    items: Vec<Bookmark>,
}

impl Bookmarks {
    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn contains(&self, url: &str) -> bool {
        self.items.iter().any(|b| b.url == url)
    }

    /// The bookmarks in `place`, in their order.
    pub fn in_place(&self, place: Place) -> impl Iterator<Item = &Bookmark> {
        self.items.iter().filter(move |b| b.place == place)
    }

    /// Adds each of `marks` that isn't bookmarked yet at the end, in their order, looking each up once (an import
    /// brings thousands), marked with `import`: what was on the other browser's bar goes on the bar, the rest among
    /// the other bookmarks. A mark without a title shows its address. How many were added.
    pub fn add_imported<'a>(
        &mut self,
        marks: impl IntoIterator<Item = Imported<'a>>,
        import: u64,
    ) -> usize {
        let mut known: std::collections::HashSet<String> =
            self.items.iter().map(|b| b.url.clone()).collect();
        let before = self.items.len();
        for m in marks {
            if !known.insert(m.url.to_string()) {
                continue;
            }
            let title = if m.title.trim().is_empty() {
                m.url
            } else {
                m.title.trim()
            };
            self.items.push(Bookmark {
                url: m.url.to_string(),
                title: title.to_string(),
                place: if m.bar { Place::Bar } else { Place::Other },
                import: Some(import),
            });
        }
        self.items.len() - before
    }

    /// Takes away what the import `import` added and the user hasn't changed since. How many went.
    pub fn undo_import(&mut self, import: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|b| b.import != Some(import));
        before - self.items.len()
    }

    /// Whether the import `import` still has bookmarks to take away.
    pub fn has_import(&self, import: u64) -> bool {
        self.items.iter().any(|b| b.import == Some(import))
    }

    /// Adds `url` (at the end) or removes it if already bookmarked. Returns true when it is now bookmarked.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if let Some(i) = self.items.iter().position(|b| b.url == url) {
            self.items.remove(i);
            false
        } else {
            let title = if title.trim().is_empty() {
                url
            } else {
                title.trim()
            };
            self.items.push(Bookmark {
                url: url.to_string(),
                title: title.to_string(),
                place: Place::Bar,
                import: None,
            });
            true
        }
    }

    pub fn remove(&mut self, url: &str) {
        self.items.retain(|b| b.url != url);
    }

    /// Renames the bookmark for `url`; an empty name shows the address. False when `url` isn't bookmarked.
    pub fn rename(&mut self, url: &str, title: &str) -> bool {
        let Some(b) = self.items.iter_mut().find(|b| b.url == url) else {
            return false;
        };
        let title = title.trim();
        b.title = if title.is_empty() { url } else { title }.to_string();
        // Changed by the user: an undone import leaves it.
        b.import = None;
        true
    }

    /// Changes a bookmark's address. False when `url` isn't bookmarked, `new` is empty, or `new` is another
    /// bookmark's address (the list never holds an address twice).
    pub fn set_url(&mut self, url: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty() || (new != url && self.contains(new)) {
            return false;
        }
        let Some(b) = self.items.iter_mut().find(|b| b.url == url) else {
            return false;
        };
        if b.title == b.url {
            b.title = new.to_string();
        }
        b.url = new.to_string();
        b.import = None;
        true
    }

    /// Moves the bookmark for `url` to `index` (the end when past it). False when `url` isn't bookmarked.
    pub fn move_to(&mut self, url: &str, index: usize) -> bool {
        let Some(from) = self.items.iter().position(|b| b.url == url) else {
            return false;
        };
        let mut b = self.items.remove(from);
        b.import = None;
        let index = index.min(self.items.len());
        self.items.insert(index, b);
        true
    }

    /// Moves the bookmark for `url` into `place`, before the `index`-th bookmark there (after its last when past
    /// them). False when `url` isn't bookmarked.
    pub fn move_to_place(&mut self, url: &str, place: Place, index: usize) -> bool {
        let Some(from) = self.items.iter().position(|b| b.url == url) else {
            return false;
        };
        let mut b = self.items.remove(from);
        b.place = place;
        b.import = None;
        let at = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, x)| x.place == place)
            .map(|(i, _)| i)
            .nth(index)
            .or_else(|| {
                self.items
                    .iter()
                    .rposition(|x| x.place == place)
                    .map(|i| i + 1)
            })
            .unwrap_or(self.items.len());
        self.items.insert(at, b);
        true
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&Bookmarks {
            version: VERSION,
            items: self.items.clone(),
        })
        .expect("serializes")
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let b: Bookmarks = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if b.version == 0 || b.version > VERSION {
            return Err(format!("unsupported bookmarks version {}", b.version));
        }
        let mut seen = std::collections::HashSet::new();
        let items = b
            .items
            .into_iter()
            .filter(|i| !i.url.is_empty() && seen.insert(i.url.clone()))
            .collect();
        Ok(Bookmarks {
            version: VERSION,
            items,
        })
    }

    /// Loads `<dir>/bookmarks.json`. A corrupt file is moved aside and an empty list is returned (never fails).
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => Self::from_json(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, dir.join("bookmarks.corrupt.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Atomic write (call off the main thread).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, &self.to_json())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imported<'a>(url: &'a str, title: &'a str, bar: bool) -> Imported<'a> {
        Imported { url, title, bar }
    }

    /// Marks not bookmarked yet go at the end in their order, once each; those there already stay where they are.
    #[test]
    fn add_imported_keeps_the_list_and_adds_the_new_once() {
        let mut b = Bookmarks::default();
        b.toggle("https://a.test/", "A");
        let added = b.add_imported(
            [
                imported("https://b.test/", " B ", true),
                imported("https://a.test/", "Other A", true),
                imported("https://c.test/", "", false),
                imported("https://b.test/", "B again", false),
            ],
            7,
        );
        assert_eq!(added, 2);
        let items: Vec<(&str, &str)> = b
            .items()
            .iter()
            .map(|m| (m.url.as_str(), m.title.as_str()))
            .collect();
        assert_eq!(
            items,
            [
                ("https://a.test/", "A"),
                ("https://b.test/", "B"),
                ("https://c.test/", "https://c.test/")
            ]
        );
    }

    #[test]
    fn toggle_dedup_and_roundtrip() {
        let mut b = Bookmarks::default();
        assert!(b.toggle("https://a.test/", "A"));
        assert!(b.toggle("https://b.test/", "  "));
        assert_eq!(b.items()[1].title, "https://b.test/");
        assert!(!b.toggle("https://a.test/", "A"));
        assert!(!b.contains("https://a.test/"));
        let dir = tempfile::tempdir().unwrap();
        b.save(dir.path()).unwrap();
        assert_eq!(Bookmarks::load(dir.path()).items(), b.items());
        let dup = br#"{"version":1,"items":[{"url":"u","title":"1"},{"url":"u","title":"2"},{"url":"","title":"x"}]}"#;
        assert_eq!(Bookmarks::from_json(dup).unwrap().items().len(), 1);
    }

    #[test]
    fn rename_set_url_and_move() {
        let mut b = Bookmarks::default();
        for (u, t) in [
            ("https://a.test/", "A"),
            ("https://b.test/", ""),
            ("https://c.test/", "C"),
        ] {
            b.toggle(u, t);
        }
        assert!(b.rename("https://a.test/", "  Apples "));
        assert_eq!(b.items()[0].title, "Apples");
        assert!(b.rename("https://a.test/", ""));
        assert_eq!(
            b.items()[0].title,
            "https://a.test/",
            "an empty name shows the address"
        );
        assert!(!b.rename("https://zzz.test/", "x"));

        assert!(
            !b.set_url("https://a.test/", "https://c.test/"),
            "never twice"
        );
        assert!(!b.set_url("https://a.test/", " "));
        assert!(b.set_url("https://b.test/", "https://bb.test/"));
        assert_eq!(b.items()[1].url, "https://bb.test/");
        assert_eq!(
            b.items()[1].title,
            "https://bb.test/",
            "a name that was the address follows it"
        );
        assert!(b.set_url("https://c.test/", "https://cc.test/"));
        assert_eq!(b.items()[2].title, "C");

        assert!(b.move_to("https://cc.test/", 0));
        assert!(b.move_to("https://a.test/", 99));
        let order: Vec<&str> = b.items().iter().map(|i| i.url.as_str()).collect();
        assert_eq!(
            order,
            ["https://cc.test/", "https://bb.test/", "https://a.test/"]
        );
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"garbage").unwrap();
        assert!(Bookmarks::load(dir.path()).items().is_empty());
        assert!(dir.path().join("bookmarks.corrupt.json").exists());
    }

    /// What was on the other browser's bar goes on the bar, the rest among the other bookmarks; an undo takes away
    /// only what that import added and the user left as it was.
    #[test]
    fn imports_keep_to_their_place_and_can_be_undone() {
        let mut b = Bookmarks::default();
        b.toggle("https://mine.test/", "Mine");
        b.add_imported(
            [
                imported("https://bar.test/", "Bar", true),
                imported("https://deep.test/", "Deep", false),
                imported("https://kept.test/", "Kept", false),
                imported("https://mine.test/", "Theirs", false),
            ],
            1,
        );
        b.add_imported([imported("https://second.test/", "Second", false)], 2);
        let urls =
            |b: &Bookmarks, p: Place| b.in_place(p).map(|m| m.url.clone()).collect::<Vec<_>>();
        assert_eq!(
            urls(&b, Place::Bar),
            ["https://mine.test/", "https://bar.test/"]
        );
        assert_eq!(
            urls(&b, Place::Other),
            [
                "https://deep.test/",
                "https://kept.test/",
                "https://second.test/"
            ]
        );
        assert!(
            b.rename("https://kept.test/", "Renamed"),
            "changed by the user"
        );
        assert!(b.has_import(1));
        assert_eq!(b.undo_import(1), 2);
        assert!(!b.has_import(1));
        assert_eq!(urls(&b, Place::Bar), ["https://mine.test/"]);
        assert_eq!(
            urls(&b, Place::Other),
            ["https://kept.test/", "https://second.test/"]
        );
    }

    /// Moving into a place puts the bookmark before the index-th one there, or after its last.
    #[test]
    fn move_to_place_within_and_between_places() {
        let mut b = Bookmarks::default();
        b.add_imported(
            [
                imported("https://a.test/", "A", true),
                imported("https://o1.test/", "O1", false),
                imported("https://b.test/", "B", true),
                imported("https://o2.test/", "O2", false),
            ],
            1,
        );
        let urls =
            |b: &Bookmarks, p: Place| b.in_place(p).map(|m| m.url.clone()).collect::<Vec<_>>();
        assert!(b.move_to_place("https://o2.test/", Place::Bar, 1));
        assert_eq!(
            urls(&b, Place::Bar),
            ["https://a.test/", "https://o2.test/", "https://b.test/"]
        );
        assert!(b.move_to_place("https://a.test/", Place::Other, 99));
        assert_eq!(
            urls(&b, Place::Other),
            ["https://o1.test/", "https://a.test/"]
        );
        assert!(b.move_to_place("https://o1.test/", Place::Other, 1));
        assert_eq!(
            urls(&b, Place::Other),
            ["https://a.test/", "https://o1.test/"]
        );
        assert!(!b.move_to_place("https://none.test/", Place::Bar, 0));
        assert!(
            b.items()
                .iter()
                .all(|m| m.url == "https://b.test/" || m.import.is_none()),
            "moved by the user"
        );
    }

    /// Today's file (no place, no import) reads as bar bookmarks; the new fields round-trip, and a bar bookmark
    /// with no import is written as before.
    #[test]
    fn the_file_stays_readable_both_ways() {
        let old = br#"{"version":1,"items":[{"url":"https://a.test/","title":"A"}]}"#;
        let b = Bookmarks::from_json(old).unwrap();
        assert_eq!(b.items()[0].place, Place::Bar);
        assert!(!String::from_utf8(b.to_json()).unwrap().contains("place"));
        let mut b = b;
        b.add_imported([imported("https://o.test/", "O", false)], 5);
        let again = Bookmarks::from_json(&b.to_json()).unwrap();
        assert_eq!(again, b);
        // What an older build reads: the same items, every one on its bar (unknown fields skipped).
        #[derive(serde::Deserialize)]
        struct OldItem {
            url: String,
        }
        #[derive(serde::Deserialize)]
        struct OldFile {
            version: u32,
            items: Vec<OldItem>,
        }
        let old: OldFile = serde_json::from_slice(&b.to_json()).unwrap();
        assert_eq!(old.version, 1);
        assert_eq!(old.items.len(), 2);
        assert_eq!(old.items[1].url, "https://o.test/");
    }
}

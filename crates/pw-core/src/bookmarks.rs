//! Bookmarks: an ordered list persisted as versioned JSON with the same atomic write as the session.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const FILE: &str = "bookmarks.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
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

    /// Adds each of `marks` (its address and title) that isn't bookmarked yet at the end, in their order, looking
    /// each up once (an import brings thousands); a mark without a title shows its address. How many were added.
    pub fn add_missing<'a>(
        &mut self,
        marks: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> usize {
        let mut known: std::collections::HashSet<String> =
            self.items.iter().map(|b| b.url.clone()).collect();
        let before = self.items.len();
        for (url, title) in marks {
            if !known.insert(url.to_string()) {
                continue;
            }
            let title = if title.trim().is_empty() {
                url
            } else {
                title.trim()
            };
            self.items.push(Bookmark {
                url: url.to_string(),
                title: title.to_string(),
            });
        }
        self.items.len() - before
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
        true
    }

    /// Moves the bookmark for `url` to `index` (the end when past it). False when `url` isn't bookmarked.
    pub fn move_to(&mut self, url: &str, index: usize) -> bool {
        let Some(from) = self.items.iter().position(|b| b.url == url) else {
            return false;
        };
        let b = self.items.remove(from);
        let index = index.min(self.items.len());
        self.items.insert(index, b);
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

    /// Marks not bookmarked yet go at the end in their order, once each; those there already stay where they are.
    #[test]
    fn add_missing_keeps_the_list_and_adds_the_new_once() {
        let mut b = Bookmarks::default();
        b.toggle("https://a.test/", "A");
        let added = b.add_missing([
            ("https://b.test/", " B "),
            ("https://a.test/", "Other A"),
            ("https://c.test/", ""),
            ("https://b.test/", "B again"),
        ]);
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
}

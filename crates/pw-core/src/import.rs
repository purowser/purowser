//! What another browser keeps, read for importing: the bookmarks and the history of a Chromium-family browser's
//! profile (its `Bookmarks` file, JSON; its `History`, an SQLite database read by the app) and the profiles' names
//! (`Local State`); a Firefox profile's (its `places.sqlite`, read by the app) and its profiles (`profiles.ini`);
//! Safari's (its `Bookmarks.plist`, read into JSON by the app, and its `History.db`).
//! Only web addresses come over; a folder's structure is flattened in the order it shows, and a bookmark right on
//! the other browser's bar (not in a folder there) says so.

use std::collections::HashMap;

/// A bookmark: its title and address, and whether it was right on the other browser's bookmarks bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub title: String,
    pub url: String,
    pub bar: bool,
}

/// A page of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visited {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Seconds since the Unix epoch.
    pub last_visit: u64,
}

/// The most bookmarks read from one file.
pub const MAX_MARKS: usize = 20_000;

/// The bookmarks of a `Bookmarks` file: the bar's first, then the other bookmarks, then the synced ones, each folder
/// in its order, depth first. Only `http` and `https` addresses.
pub fn chromium_bookmarks(json: &[u8]) -> Result<Vec<Mark>, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let roots = v
        .get("roots")
        .and_then(serde_json::Value::as_object)
        .ok_or("no bookmarks in this file")?;
    let mut out = Vec::new();
    for root in ["bookmark_bar", "other", "synced"] {
        if let Some(node) = roots.get(root) {
            walk(node, &mut out, 0, root == "bookmark_bar");
        }
    }
    Ok(out)
}

/// `on_bar`: `node` is the bar's own folder (its direct bookmarks are on the bar).
fn walk(node: &serde_json::Value, out: &mut Vec<Mark>, depth: usize, on_bar: bool) {
    if out.len() >= MAX_MARKS || depth > 64 {
        return;
    }
    match node.get("type").and_then(serde_json::Value::as_str) {
        Some("url") => {
            let url = node
                .get("url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                let title = node
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                out.push(Mark {
                    title: title.trim().to_string(),
                    url: url.to_string(),
                    bar: on_bar && depth == 1,
                });
            }
        }
        _ => {
            if let Some(children) = node.get("children").and_then(serde_json::Value::as_array) {
                for c in children {
                    walk(c, out, depth + 1, on_bar && depth == 0);
                }
            }
        }
    }
}

/// The bookmarks of Safari's `Bookmarks.plist` (read into JSON: dictionaries, arrays, strings): the bar's
/// (`BookmarksBar`) first, then the menu's and any other folder's, each in its order, depth first; not the Reading
/// List (pages kept to read, not bookmarks). Only `http` and `https` addresses; a bookmark right on the bar says so.
pub fn safari_bookmarks(root: &serde_json::Value) -> Vec<Mark> {
    fn walk(node: &serde_json::Value, out: &mut Vec<Mark>, depth: usize, on_bar: bool) {
        if out.len() >= MAX_MARKS || depth > 64 {
            return;
        }
        let kind = node
            .get("WebBookmarkType")
            .and_then(serde_json::Value::as_str);
        if kind == Some("WebBookmarkTypeLeaf") {
            let url = node
                .get("URLString")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                let title = node
                    .get("URIDictionary")
                    .and_then(|d| d.get("title"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                out.push(Mark {
                    title: title.trim().to_string(),
                    url: url.to_string(),
                    bar: on_bar,
                });
            }
            return;
        }
        if let Some(children) = node.get("Children").and_then(serde_json::Value::as_array) {
            for c in children {
                walk(c, out, depth + 1, false);
            }
        }
    }
    let Some(top) = root.get("Children").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    fn title(n: &serde_json::Value) -> &str {
        n.get("Title")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
    }
    let mut out = Vec::new();
    // The bar first: its own bookmarks are on it, those in its folders aren't.
    for bar in top.iter().filter(|n| title(n) == "BookmarksBar") {
        for c in bar
            .get("Children")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let leaf = c.get("WebBookmarkType").and_then(serde_json::Value::as_str)
                == Some("WebBookmarkTypeLeaf");
            walk(c, &mut out, 1, leaf);
        }
    }
    for n in top
        .iter()
        .filter(|n| title(n) != "BookmarksBar" && title(n) != "com.apple.ReadingList")
    {
        walk(n, &mut out, 0, false);
    }
    out
}

/// A Safari history time (microseconds since 2001-01-01, UTC, as the import reads its seconds) in seconds since the
/// Unix epoch; 0 for none.
pub fn safari_time(micros: i64) -> u64 {
    const EPOCH_GAP: i64 = 978_307_200;
    if micros <= 0 {
        return 0;
    }
    (micros / 1_000_000 + EPOCH_GAP).max(0) as u64
}

/// A Chromium time (microseconds since 1601-01-01, UTC) in seconds since the Unix epoch; 0 for none.
pub fn chromium_time(micros: i64) -> u64 {
    const EPOCH_GAP: i64 = 11_644_473_600;
    (micros / 1_000_000 - EPOCH_GAP).max(0) as u64
}

/// A Firefox time (microseconds since the Unix epoch) in seconds; 0 for none.
pub fn firefox_time(micros: i64) -> u64 {
    (micros / 1_000_000).max(0) as u64
}

/// A Firefox profile in `profiles.ini`: its name, and its folder (relative to the ini's folder when `relative`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirefoxProfile {
    pub name: String,
    pub path: String,
    pub relative: bool,
}

/// The profiles a Firefox `profiles.ini` lists (its `[Profile…]` sections), in its order.
pub fn firefox_profiles(ini: &str) -> Vec<FirefoxProfile> {
    let mut out = Vec::new();
    let mut current: Option<FirefoxProfile> = None;
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            out.extend(current.take().filter(|p| !p.path.is_empty()));
            if line.starts_with("[Profile") {
                current = Some(FirefoxProfile {
                    name: String::new(),
                    path: String::new(),
                    relative: true,
                });
            }
            continue;
        }
        let (Some(p), Some((key, value))) = (current.as_mut(), line.split_once('=')) else {
            continue;
        };
        match key.trim() {
            "Name" => p.name = value.trim().to_string(),
            "Path" => p.path = value.trim().to_string(),
            "IsRelative" => p.relative = value.trim() != "0",
            _ => {}
        }
    }
    out.extend(current.filter(|p| !p.path.is_empty()));
    out
}

/// The profiles' names a `Local State` file gives, by the profile's folder (`Default`, `Profile 1`).
pub fn profile_names(local_state: &[u8]) -> HashMap<String, String> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(local_state) else {
        return HashMap::new();
    };
    v.pointer("/profile/info_cache")
        .and_then(serde_json::Value::as_object)
        .map(|cache| {
            cache
                .iter()
                .filter_map(|(dir, info)| {
                    let name = info.get("name")?.as_str()?.trim();
                    (!name.is_empty()).then(|| (dir.clone(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_flattened_in_order() {
        let json = br#"{"roots": {
            "bookmark_bar": {"type": "folder", "children": [
                {"type": "url", "name": " Docs ", "url": "https://docs.test/"},
                {"type": "folder", "name": "Work", "children": [
                    {"type": "url", "name": "Tracker", "url": "https://work.test/t"},
                    {"type": "url", "name": "Local", "url": "file:///Users/x/a.html"}
                ]},
                {"type": "url", "name": "Script", "url": "javascript:alert(1)"}
            ]},
            "other": {"type": "folder", "children": [{"type": "url", "name": "", "url": "http://other.test"}]},
            "synced": {"type": "folder", "children": []}
        }, "version": 1}"#;
        let marks = chromium_bookmarks(json).unwrap();
        let urls: Vec<&str> = marks.iter().map(|m| m.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://docs.test/",
                "https://work.test/t",
                "http://other.test"
            ]
        );
        assert_eq!(marks[0].title, "Docs");
        let bar: Vec<bool> = marks.iter().map(|m| m.bar).collect();
        assert_eq!(
            bar,
            [true, false, false],
            "only a bookmark right on the bar is on it"
        );
        assert!(chromium_bookmarks(b"{}").is_err());
        assert!(chromium_bookmarks(b"not json").is_err());
    }

    #[test]
    fn safari_bookmarks_bar_first_then_the_rest_but_not_the_reading_list() {
        let plist = serde_json::json!({"Children": [
            {"Title": "History", "WebBookmarkType": "WebBookmarkTypeProxy"},
            {"Title": "BookmarksMenu", "WebBookmarkType": "WebBookmarkTypeList", "Children": [
                {"WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": "https://menu.test/", "URIDictionary": {"title": "Menu"}}
            ]},
            {"Title": "BookmarksBar", "WebBookmarkType": "WebBookmarkTypeList", "Children": [
                {"WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": "https://bar.test/", "URIDictionary": {"title": " Bar "}},
                {"Title": "Folder", "WebBookmarkType": "WebBookmarkTypeList", "Children": [
                    {"WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": "https://deep.test/", "URIDictionary": {"title": "Deep"}},
                    {"WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": "file:///etc/hosts", "URIDictionary": {"title": "File"}}
                ]}
            ]},
            {"Title": "com.apple.ReadingList", "WebBookmarkType": "WebBookmarkTypeList", "Children": [
                {"WebBookmarkType": "WebBookmarkTypeLeaf", "URLString": "https://later.test/", "URIDictionary": {"title": "Later"}}
            ]}
        ]});
        let marks = safari_bookmarks(&plist);
        let got: Vec<(&str, &str, bool)> = marks
            .iter()
            .map(|m| (m.url.as_str(), m.title.as_str(), m.bar))
            .collect();
        assert_eq!(
            got,
            [
                ("https://bar.test/", "Bar", true),
                ("https://deep.test/", "Deep", false),
                ("https://menu.test/", "Menu", false),
            ]
        );
        assert!(safari_bookmarks(&serde_json::json!({})).is_empty());
        // 2026-01-01T00:00:00Z is 788 918 400 s after 2001-01-01.
        assert_eq!(safari_time(788_918_400_000_000), 1_767_225_600);
        assert_eq!(safari_time(0), 0);
    }

    #[test]
    fn firefox_profiles_listed() {
        let ini = "[General]\nStartWithLastProfile=1\n\n[Profile1]\nName=default\nIsRelative=1\nPath=Profiles/a.default\n\n\
                   [Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/b.default-release\nDefault=1\n\n\
                   [Profile2]\nName=elsewhere\nIsRelative=0\nPath=/Volumes/x/p\n[Install4F96]\nDefault=Profiles/b\n";
        let p = firefox_profiles(ini);
        assert_eq!(p.len(), 3);
        assert_eq!(
            (p[1].name.as_str(), p[1].path.as_str()),
            ("default-release", "Profiles/b.default-release")
        );
        assert!(!p[2].relative);
        assert_eq!(firefox_time(1_767_225_600_000_000), 1_767_225_600);
    }

    #[test]
    fn times_and_names() {
        // 2026-01-01T00:00:00Z.
        assert_eq!(chromium_time(13_411_699_200_000_000), 1_767_225_600);
        assert_eq!(chromium_time(0), 0);
        let names = profile_names(
            br#"{"profile": {"info_cache": {"Default": {"name": "Person 1"}, "Profile 2": {"name": "Work"}, "Profile 3": {"name": " "}}}}"#,
        );
        assert_eq!(names.get("Default").map(String::as_str), Some("Person 1"));
        assert_eq!(names.get("Profile 2").map(String::as_str), Some("Work"));
        assert!(!names.contains_key("Profile 3"));
        assert!(profile_names(b"[]").is_empty());
    }
}

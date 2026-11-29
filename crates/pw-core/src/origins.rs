//! Origins whose pages were opened in a profile (`scheme://host[:port]`), for exporting their site data:
//! WebKit lists the sites that have data only by registrable domain, while storage belongs to full origins.
//! Kept in `origins.json`, newest last, at most [`MAX`] (the oldest go first).

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "origins.json";
pub const MAX: usize = 10_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origins {
    list: Vec<String>,
}

/// `https://a.example:8443` from any http(s) URL; `None` for other schemes.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host_port.is_empty() {
        return None;
    }
    let lower = host_port.to_ascii_lowercase();
    let default = if scheme == "https" { ":443" } else { ":80" };
    Some(format!(
        "{scheme}://{}",
        lower.strip_suffix(default).unwrap_or(&lower)
    ))
}

impl Origins {
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Records `url`'s origin; true if that changed anything.
    pub fn record(&mut self, url: &str) -> bool {
        let Some(o) = origin_of(url) else {
            return false;
        };
        if self.list.last() == Some(&o) {
            return false;
        }
        self.list.retain(|x| x != &o);
        self.list.push(o);
        if self.list.len() > MAX {
            self.list.drain(..self.list.len() - MAX);
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(String::as_str)
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("origins serialize")
    }

    pub fn save_bytes(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_normalized() {
        assert_eq!(
            origin_of("https://Shop.Example/a?b#c").as_deref(),
            Some("https://shop.example")
        );
        assert_eq!(
            origin_of("https://a.test:443/").as_deref(),
            Some("https://a.test")
        );
        assert_eq!(
            origin_of("http://127.0.0.1:8080/x").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            origin_of("http://user:pw@a.test/").as_deref(),
            Some("http://a.test")
        );
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("file:///tmp/x"), None);
    }

    #[test]
    fn recent_first_bounded_and_round_trips() {
        let mut o = Origins::default();
        assert!(o.record("https://a.test/1"));
        assert!(!o.record("https://a.test/2"), "same origin again");
        assert!(o.record("https://b.test/"));
        assert!(o.record("https://a.test/3"), "moves to the end");
        assert_eq!(
            o.iter().collect::<Vec<_>>(),
            ["https://b.test", "https://a.test"]
        );
        for i in 0..MAX + 5 {
            o.record(&format!("https://h{i}.test/"));
        }
        assert_eq!(o.iter().count(), MAX);
        let back: Origins = serde_json::from_slice(&o.to_json()).unwrap();
        assert_eq!(back, o);
    }
}

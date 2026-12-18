//! Resolves address bar input into a URL or a search.

/// Default search template; `{query}` is replaced with the percent-encoded query.
pub const DEFAULT_SEARCH: &str = "https://www.google.com/search?q={query}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// A full URL to load.
    Url(String),
    /// A search query and its search URL.
    Search { query: String, url: String },
}

impl Resolved {
    pub fn url(&self) -> &str {
        match self {
            Self::Url(u) => u,
            Self::Search { url, .. } => url,
        }
    }
}

/// Schemes the address bar opens directly. `javascript:` is deliberately absent (paste attacks).
const SCHEMES: &[&str] = &[
    "http",
    "https",
    "file",
    "about",
    "data",
    "mailto",
    "tel",
    "ftp",
    "view-source",
];

pub fn resolve(input: &str, search_template: &str) -> Option<Resolved> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(q) = text.strip_prefix('?') {
        let q = q.trim();
        return (!q.is_empty()).then(|| search(q, search_template));
    }
    if text.chars().any(char::is_whitespace) {
        return Some(search(text, search_template));
    }
    if let Some((scheme, rest)) = text.split_once(':') {
        let lower = scheme.to_ascii_lowercase();
        // The browser's own pages, as one address however typed (`purowser:history`, `PUROWSER://history/`).
        if lower == "purowser" {
            let page = rest.trim_matches('/').to_ascii_lowercase();
            if !page.is_empty() && page.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Some(Resolved::Url(format!("purowser://{page}")));
            }
            return Some(search(text, search_template));
        }
        if SCHEMES.contains(&lower.as_str()) {
            // Bare "http:" or half-typed input like "https:/" falls back to search
            let needs_host = matches!(lower.as_str(), "http" | "https" | "ftp");
            if !needs_host || !rest.trim_start_matches('/').is_empty() {
                return Some(Resolved::Url(text.to_string()));
            }
            return Some(search(text, search_template));
        }
    }
    if let Some(url) = host_like(text) {
        return Some(Resolved::Url(url));
    }
    Some(search(text, search_template))
}

/// Scheme-less input that looks like an address: `github.com`, `localhost:3000/x`, `192.168.1.1`, `[::1]:8080`, `bücher.de`.
fn host_like(text: &str) -> Option<String> {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let authority = &text[..end];
    let (host, port) = split_port(authority)?;
    let local = host.eq_ignore_ascii_case("localhost") || is_ipv4(host) || host.starts_with('[');
    if local {
        return Some(format!("http://{text}"));
    }
    if port.is_some() && !host.contains('.') {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return None;
    }
    let label_ok = |l: &str| {
        !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    if !labels.iter().all(|l| label_ok(l)) {
        return None;
    }
    // TLD: at least 2 letters (Unicode included) or punycode
    let tld = labels[labels.len() - 1];
    let tld_ok = tld.starts_with("xn--")
        || (tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic));
    tld_ok.then(|| format!("https://{text}"))
}

fn split_port(authority: &str) -> Option<(&str, Option<u16>)> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let close = rest.find(']')?;
        let after = &rest[close + 1..];
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p.parse().ok()?),
            None if after.is_empty() => None,
            None => return None,
        };
        return Some((&authority[..close + 2], port));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => Some((h, Some(p.parse().ok()?))),
        None => Some((authority, None)),
    }
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
}

fn search(query: &str, template: &str) -> Resolved {
    Resolved::Search {
        query: query.to_string(),
        url: template.replace("{query}", &percent_encode(query)),
    }
}

/// Percent-encodes every byte outside RFC 3986 unreserved (UTF-8).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_browsers_own_pages_resolve_to_one_address() {
        for typed in [
            "purowser://history",
            "purowser:history",
            "PUROWSER://History/",
        ] {
            assert_eq!(
                super::resolve(typed, "https://s.example/?q={q}").map(|r| r.url().to_string()),
                Some("purowser://history".to_string()),
                "{typed}"
            );
        }
        assert!(
            super::resolve("purowser://history?x=<b>", "https://s.example/?q={q}")
                .is_some_and(|r| r.url().starts_with("https://s.example/")),
            "anything else is a search"
        );
    }

    use super::*;
    use proptest::prelude::*;

    fn r(s: &str) -> Resolved {
        resolve(s, DEFAULT_SEARCH).unwrap()
    }

    fn is_url(s: &str, expected: &str) {
        assert_eq!(r(s), Resolved::Url(expected.into()), "input: {s:?}");
    }

    fn is_search(s: &str) {
        assert!(
            matches!(r(s), Resolved::Search { .. }),
            "input: {s:?} → {:?}",
            r(s)
        );
    }

    #[test]
    fn urls() {
        is_url("github.com", "https://github.com");
        is_url("  github.com/rust-lang  ", "https://github.com/rust-lang");
        is_url("https://example.com/a?b=1", "https://example.com/a?b=1");
        is_url("HTTP://example.com", "HTTP://example.com");
        is_url("localhost:3000", "http://localhost:3000");
        is_url("localhost", "http://localhost");
        is_url("127.0.0.1:8080/x", "http://127.0.0.1:8080/x");
        is_url("192.168.1.1", "http://192.168.1.1");
        is_url("[::1]:8080", "http://[::1]:8080");
        is_url("bücher.de", "https://bücher.de");
        is_url("xn--bcher-kva.de", "https://xn--bcher-kva.de");
        is_url(
            "sub.domain.co.uk/path#frag",
            "https://sub.domain.co.uk/path#frag",
        );
        is_url("about:blank", "about:blank");
        is_url("file:///Users/x/a.html", "file:///Users/x/a.html");
        is_url("mailto:a@b.com", "mailto:a@b.com");
    }

    #[test]
    fn searches() {
        is_search("rust programming");
        is_search("what is a.b");
        is_search("hello");
        is_search("?github.com");
        is_search("javascript:alert(1)");
        is_search("a.b1");
        is_search("example.c");
        is_search("http:");
        is_search("foo:bar");
        is_search("1.2.3");
        is_search("user@example.com");
    }

    #[test]
    fn search_url_is_encoded() {
        match r("naïve café & a+b") {
            Resolved::Search { query, url } => {
                assert_eq!(query, "naïve café & a+b");
                assert_eq!(
                    url,
                    "https://www.google.com/search?q=na%C3%AFve%20caf%C3%A9%20%26%20a%2Bb"
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(resolve("   ", DEFAULT_SEARCH), None);
        assert_eq!(resolve("?  ", DEFAULT_SEARCH), None);
    }

    proptest! {
        /// No input panics; every non-empty input becomes a URL or a search, and search URLs are ASCII.
        #[test]
        fn never_panics(s in "\\PC{0,64}") {
            if let Some(res) = resolve(&s, DEFAULT_SEARCH) {
                if let Resolved::Search { url, .. } = &res {
                    prop_assert!(url.is_ascii());
                }
                prop_assert!(!res.url().is_empty());
            } else {
                prop_assert!(s.trim().is_empty() || s.trim() == "?" || s.trim().strip_prefix('?').is_some_and(|q| q.trim().is_empty()));
            }
        }
    }
}

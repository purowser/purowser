//! The page `view-source:<address>` shows: a document's source in numbered lines (the numbers are drawn by the
//! page's style, so they are never selected or copied with the text), coloured as HTML, CSS or JavaScript, with
//! `href` and `src` values as links to their own sources and a switch that wraps long lines. Everything of the
//! source is escaped: none of it runs.

use crate::highlight::{self, Kind, Lang};

/// Coloured up to this many bytes; a larger source is shown plain (thousands of coloured pieces, each an element of
/// its own, would make the tab slow to draw).
pub const COLOR_LIMIT: usize = 1024 * 1024;

/// The scheme of the viewer's addresses.
pub const SCHEME: &str = "view-source";

/// The viewer's address for the document at `url`.
pub fn address(url: &str) -> String {
    format!("{SCHEME}:{url}")
}

/// The document a viewer's address shows the source of: a web address (`http`, `https`), never another
/// `view-source:` or a page of the browser's own.
pub fn target(address: &str) -> Option<&str> {
    let url = address.strip_prefix(SCHEME)?.strip_prefix(':')?;
    let scheme = url.split(':').next()?.to_ascii_lowercase();
    (matches!(scheme.as_str(), "http" | "https") && url.contains("://")).then_some(url)
}

/// The words the viewer shows.
pub struct Strings<'a> {
    /// The tab's title.
    pub title: &'a str,
    /// The wrap switch.
    pub wrap: &'a str,
}

/// The viewer's look: the source in the system's monospaced font, a line's number in a column before it; tags,
/// attributes, values, comments, keywords, strings, numbers, properties and selectors each in a colour of their own,
/// in light and in dark.
const STYLE: &str = "body{margin:0;font:12px/1.5 ui-monospace,Menlo,monospace}\
.bar{position:sticky;top:0;display:flex;justify-content:flex-end;padding:5px 14px;background:Canvas;\
border-bottom:1px solid color-mix(in srgb,CanvasText 12%,transparent);font:12px -apple-system,system-ui,sans-serif;z-index:1}\
.bar label{display:flex;gap:6px;align-items:center;color:color-mix(in srgb,CanvasText 70%,transparent)}\
.src{counter-reset:line;padding:8px 0;tab-size:4}\
.row{position:relative;padding:0 16px 0 calc(var(--g) + 28px);white-space:pre;min-height:1.5em}\
.wrap .row{white-space:pre-wrap;word-break:break-all}\
.row::before{counter-increment:line;content:counter(line);position:absolute;left:0;width:calc(var(--g) + 12px);\
text-align:right;color:color-mix(in srgb,CanvasText 38%,transparent)}\
.row:target{background:color-mix(in srgb,Highlight 30%,transparent)}\
a{color:inherit;text-decoration:underline;text-decoration-color:color-mix(in srgb,currentColor 45%,transparent)}\
.t{color:#a626a4}.a{color:#b76b01}.v{color:#2f57c4}.c{color:#6a737d;font-style:italic}.d{color:#8a8f98}\
.e{color:#c2410c}.k{color:#a626a4}.s{color:#0f7b5f}.n{color:#b45309}.p{color:#2f57c4}.l{color:#a626a4}.r{color:#c2410c}\
@media (prefers-color-scheme:dark){.t{color:#d58cf7}.a{color:#f0b46b}.v{color:#8cb4ff}.c{color:#8b949e}.d{color:#8b949e}\
.e{color:#ff9e64}.k{color:#d58cf7}.s{color:#7ee0b8}.n{color:#f6c177}.p{color:#8cb4ff}.l{color:#d58cf7}.r{color:#ff9e64}}";

/// The viewer for the source of the document at `url`. `wrap`: long lines wrap; `key`: the document's own, which
/// its switch sends with what it asks the browser to remember (`view-source:?wrap=1&key=…`).
pub fn page(url: &str, source: &str, wrap: bool, key: &str, strings: &Strings) -> String {
    let lang = Lang::guess(url, source);
    let pieces = if source.len() <= COLOR_LIMIT {
        highlight::highlight(source, lang)
    } else {
        vec![(Kind::Text, source)]
    };
    // What the document's relative addresses resolve against: its first `<base href>`, else its own address.
    let base = (lang == Lang::Html)
        .then(|| base_of(url, &pieces))
        .flatten();
    let base = base.as_deref().unwrap_or(url);
    // A source ending with a line break has no line after it.
    let lines = (source.matches('\n').count() + usize::from(!source.ends_with('\n'))).max(1);
    let digits = lines.to_string().len();
    let mut rows = String::with_capacity(source.len() + source.len() / 3 + lines * 32);
    let mut n = 1;
    rows.push_str("<div class=row id=L1>");
    // The attribute the next value belongs to (HTML): `href` and `src` values are links.
    let mut attr: Option<String> = None;
    for (kind, piece) in pieces {
        let link = (lang == Lang::Html
            && kind == Kind::Value
            && matches!(attr.as_deref(), Some("href" | "src"))
            && !piece.contains('\n'))
        .then(|| link_of(base, piece))
        .flatten();
        match kind {
            Kind::Attr => attr = Some(piece.to_ascii_lowercase()),
            Kind::Tag => attr = None,
            _ => {}
        }
        let class = kind.class();
        for (i, segment) in piece.split('\n').enumerate() {
            if i > 0 {
                n += 1;
                rows.push_str("</div>\n<div class=row id=L");
                rows.push_str(&n.to_string());
                rows.push('>');
            }
            let segment = segment.strip_suffix('\r').unwrap_or(segment);
            if segment.is_empty() {
                continue;
            }
            if let Some(class) = class {
                rows.push_str("<span class=");
                rows.push_str(class);
                rows.push('>');
            }
            match &link {
                Some((open, inner, close, to)) => {
                    escape_into(&mut rows, open);
                    rows.push_str("<a href=\"");
                    escape_into(&mut rows, &address(to));
                    rows.push_str("\">");
                    escape_into(&mut rows, inner);
                    rows.push_str("</a>");
                    escape_into(&mut rows, close);
                }
                None => escape_into(&mut rows, segment),
            }
            if class.is_some() {
                rows.push_str("</span>");
            }
        }
    }
    if source.ends_with('\n') && n > 1 {
        let empty = format!("</div>\n<div class=row id=L{n}>");
        if rows.ends_with(&empty) {
            rows.truncate(rows.len() - empty.len());
        }
    }
    rows.push_str("</div>");
    let mut title = String::new();
    escape_into(&mut title, strings.title);
    let mut label = String::new();
    escape_into(&mut label, strings.wrap);
    format!(
        "<!doctype html><meta charset=utf-8><meta name=color-scheme content='light dark'>\
         <meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'; \
         script-src 'nonce-{key}'; img-src {SCHEME}:\"><title>{title}</title><style>{STYLE}</style>\
         <div class=bar><label><input type=checkbox id=wrap{checked}>{label}</label></div>\
         <div class='src{wrapped}' style='--g:{digits}ch'>{rows}</div>\
         <script nonce={key}>{{ const w = document.getElementById('wrap'), s = document.querySelector('.src');\
         w.onchange = () => {{ s.classList.toggle('wrap', w.checked); \
         new Image().src = '{SCHEME}:?wrap=' + (w.checked ? 1 : 0) + '&key={key}'; }}; }}</script>",
        checked = if wrap { " checked" } else { "" },
        wrapped = if wrap { " wrap" } else { "" },
    )
}

/// The web address a document's first `<base href>` gives (resolved against the document's own `url`), from its
/// HTML pieces.
fn base_of(url: &str, pieces: &[(Kind, &str)]) -> Option<String> {
    let (mut in_base, mut href) = (false, false);
    for (kind, piece) in pieces {
        match kind {
            // A tag's name opens it (`<base`); its end (`>`, `/>`) closes it.
            Kind::Tag => {
                in_base = piece.eq_ignore_ascii_case("<base");
                href = false;
            }
            Kind::Attr if in_base => href = piece.eq_ignore_ascii_case("href"),
            Kind::Value if in_base && href => return link_of(url, piece).map(|(.., to)| to),
            _ => {}
        }
    }
    None
}

/// An attribute value (its quotes included) as a link: the quote before, the address as written, the quote after,
/// and the web address it resolves to against the document's own. `None` for what isn't a web address (`#part`,
/// `data:`, `javascript:`, `mailto:`).
fn link_of<'a>(base: &str, value: &'a str) -> Option<(&'a str, &'a str, &'a str, String)> {
    let (open, inner, close) = match value.as_bytes().first() {
        Some(q @ (b'"' | b'\'')) if value.len() >= 2 && value.as_bytes()[value.len() - 1] == *q => {
            (
                &value[..1],
                &value[1..value.len() - 1],
                &value[value.len() - 1..],
            )
        }
        _ => ("", value, ""),
    };
    let written = inner.trim().replace("&amp;", "&").replace("&#38;", "&");
    if written.is_empty() || written.starts_with('#') {
        return None;
    }
    let to = resolve(base, &written)?;
    let scheme = to.split(':').next()?.to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https").then_some((open, inner, close, to))
}

/// `rel` resolved against the web address `base` (RFC 3986's steps for the forms pages use), without its `#part`.
pub fn resolve(base: &str, rel: &str) -> Option<String> {
    let rel = rel.split('#').next().unwrap_or(rel);
    let has_scheme = rel.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    }) && rel.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    if has_scheme {
        return Some(rel.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let host_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path_query) = rest.split_at(host_end);
    let path = path_query.split('?').next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    if let Some(r) = rel.strip_prefix("//") {
        return Some(format!("{scheme}://{r}"));
    }
    if rel.is_empty() {
        return Some(format!("{scheme}://{authority}{path_query}"));
    }
    if rel.starts_with('?') {
        return Some(format!("{scheme}://{authority}{path}{rel}"));
    }
    let (rel_path, query) = match rel.find('?') {
        Some(i) => rel.split_at(i),
        None => (rel, ""),
    };
    let merged = if rel_path.starts_with('/') {
        rel_path.to_string()
    } else {
        format!("{}{rel_path}", &path[..=path.rfind('/').unwrap_or(0)])
    };
    Some(format!(
        "{scheme}://{authority}{}{query}",
        without_dots(&merged)
    ))
}

/// A path with its `.` and `..` segments taken out.
fn without_dots(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    let last = segments.len() - 1;
    for (i, s) in segments.iter().enumerate() {
        match *s {
            "." => {
                if i == last {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if i == last {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    let joined = out.join("/");
    if joined.starts_with('/') {
        joined
    } else {
        format!("/{joined}")
    }
}

fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRINGS: Strings = Strings {
        title: "Source of https://site.test/a/b.html",
        wrap: "Wrap lines",
    };

    #[test]
    fn addresses() {
        assert_eq!(
            address("https://site.test/"),
            "view-source:https://site.test/"
        );
        assert_eq!(
            target("view-source:https://site.test/x?y"),
            Some("https://site.test/x?y")
        );
        assert_eq!(
            target("view-source:HTTP://site.test/"),
            Some("HTTP://site.test/")
        );
        assert_eq!(target("view-source:view-source:https://site.test/"), None);
        assert_eq!(target("view-source:purowser://history"), None);
        assert_eq!(target("view-source:javascript:alert(1)"), None);
        assert_eq!(target("view-source:?wrap=1"), None);
        assert_eq!(target("https://site.test/"), None);
    }

    #[test]
    fn relative_addresses_resolve() {
        let base = "https://site.test/a/b.html?q=1#top";
        let r = |rel| resolve(base, rel);
        assert_eq!(r("c.js").as_deref(), Some("https://site.test/a/c.js"));
        assert_eq!(r("./c.js").as_deref(), Some("https://site.test/a/c.js"));
        assert_eq!(r("../c.css").as_deref(), Some("https://site.test/c.css"));
        assert_eq!(
            r("../../../c.css").as_deref(),
            Some("https://site.test/c.css")
        );
        assert_eq!(r("/x/y?z=1").as_deref(), Some("https://site.test/x/y?z=1"));
        assert_eq!(
            r("//cdn.test/lib.js").as_deref(),
            Some("https://cdn.test/lib.js")
        );
        assert_eq!(r("?p=2").as_deref(), Some("https://site.test/a/b.html?p=2"));
        assert_eq!(r("d/#part").as_deref(), Some("https://site.test/a/d/"));
        assert_eq!(
            r("http://other.test/").as_deref(),
            Some("http://other.test/")
        );
        assert_eq!(
            resolve("https://site.test", "x.js").as_deref(),
            Some("https://site.test/x.js")
        );
    }

    #[test]
    fn lines_are_numbered_rows_and_nothing_runs() {
        let source = "<!doctype html>\r\n<title>T</title>\n<script>alert('x')</script>\n\n<p>end";
        let html = page("https://site.test/a/b.html", source, false, "k1", &STRINGS);
        assert_eq!(html.matches("class=row").count(), 5);
        assert!(html.contains("<div class=row id=L5>"));
        assert!(!html.contains("<script>alert"), "the source is escaped");
        assert!(html.contains("&lt;"));
        assert!(!html.contains('\r'));
        // A last line break opens no empty line after it.
        let ended = page("https://site.test/", "a\nb\n", true, "k", &STRINGS);
        assert_eq!(ended.matches("class=row").count(), 2);
        assert!(html.contains("class='src'"), "not wrapped");
        assert!(page("https://site.test/", "x", true, "k1", &STRINGS).contains("class='src wrap'"));
        // The only script is the viewer's own, by its nonce.
        assert_eq!(html.matches("<script nonce=k1>").count(), 1);
        assert!(html.contains("script-src 'nonce-k1'"));
    }

    #[test]
    fn href_and_src_are_links_to_their_sources() {
        let source = r##"<a href="../next.html?a=1&amp;b=2">n</a><img src='/i.png'><a href="#top">t</a>
<a href="mailto:x@site.test">m</a><a href=javascript:void(0)>j</a><a title="c.html">x</a>"##;
        let html = page("https://site.test/a/b.html", source, true, "k", &STRINGS);
        assert!(
            html.contains(
                "&quot;<a href=\"view-source:https://site.test/next.html?a=1&amp;b=2\">../next.html?a=1&amp;amp;b=2</a>&quot;"
            ),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"view-source:https://site.test/i.png\">/i.png</a>"),
            "{html}"
        );
        assert_eq!(html.matches("<a href=\"view-source:").count(), 2, "{html}");
    }

    /// The document's first `<base href>` is what its relative addresses resolve against.
    #[test]
    fn links_follow_the_documents_base() {
        let source = r#"<head><BASE target=_top HREF="/deep/dir/"><base href="/ignored/"></head><a href="x.html">x</a>"#;
        let html = page("https://site.test/a/b.html", source, true, "k", &STRINGS);
        assert!(
            html.contains("<a href=\"view-source:https://site.test/deep/dir/x.html\">x.html</a>"),
            "{html}"
        );
        let other = r#"<base href="https://cdn.test/v2/"><script src="app.js"></script>"#;
        let html = page("https://site.test/", other, true, "k", &STRINGS);
        assert!(
            html.contains("<a href=\"view-source:https://cdn.test/v2/app.js\">app.js</a>"),
            "{html}"
        );
    }

    #[test]
    fn a_large_source_stays_plain() {
        let source = "<p>x</p>\n".repeat(COLOR_LIMIT / 9 + 10);
        let html = page("https://site.test/", &source, true, "k", &STRINGS);
        assert!(!html.contains("<span class=t>"));
        assert_eq!(
            html.matches("class=row").count(),
            source.matches('\n').count()
        );
    }
}

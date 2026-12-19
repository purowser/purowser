//! Which text encoding a document's bytes are in, decided as a browser decides it: a byte order mark first, then
//! what the server declared (the `charset` of its `Content-Type`), then, for HTML, a `<meta>` in the document's first
//! 1024 bytes; else UTF-8 when the bytes are UTF-8, and windows-1252 when they aren't (what browsers fall back to).
//! The labels pages use are read as the WHATWG Encoding Standard reads them (`iso-8859-9` is windows-1254).

/// What a document's first bytes are looked at for a `<meta>` that names its encoding.
const META_WINDOW: usize = 1024;

/// The encoding to decode `bytes` with (a lowercase name; `"utf-8"` for UTF-8) and how many bytes of byte order mark
/// come first. `declared`: the server's `charset`; `html`: the document's own `<meta>` counts too.
pub fn detect(bytes: &[u8], declared: Option<&str>, html: bool) -> (String, usize) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return ("utf-8".into(), 3);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return ("utf-16le".into(), 2);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return ("utf-16be".into(), 2);
    }
    if let Some(name) = declared.and_then(name_of) {
        return (name, 0);
    }
    if html && let Some(name) = meta(bytes).as_deref().and_then(name_of) {
        // A document read as ASCII to find its `<meta>` isn't UTF-16, whatever that says.
        let name = if name.starts_with("utf-16") {
            "utf-8".to_string()
        } else {
            name
        };
        return (name, 0);
    }
    let name = if std::str::from_utf8(bytes).is_ok() {
        "utf-8"
    } else {
        "windows-1252"
    };
    (name.into(), 0)
}

/// The encoding a label names (`"Latin1"`, `"iso-8859-9"`, `"UTF8"`), as a lowercase name; `None` for no name.
pub fn name_of(label: &str) -> Option<String> {
    let label = label
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_ascii_lowercase();
    if label.is_empty()
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))
    {
        return None;
    }
    let name = match label.as_str() {
        "utf8" | "utf-8" | "unicode-1-1-utf-8" | "unicode11utf8" | "unicode20utf8"
        | "x-unicode20utf8" => "utf-8",
        "ascii" | "us-ascii" | "ansi_x3.4-1968" | "latin1" | "l1" | "iso-8859-1" | "iso8859-1"
        | "iso88591" | "iso_8859-1" | "iso_8859-1:1987" | "iso-ir-100" | "cp819" | "ibm819"
        | "csisolatin1" | "cp1252" | "x-cp1252" | "windows-1252" => "windows-1252",
        "latin5" | "l5" | "iso-8859-9" | "iso8859-9" | "iso88599" | "iso_8859-9"
        | "iso_8859-9:1989" | "iso-ir-148" | "csisolatin5" | "cp1254" | "x-cp1254"
        | "windows-1254" => "windows-1254",
        "shift_jis" | "shift-jis" | "sjis" | "x-sjis" | "ms_kanji" | "ms932" | "windows-31j"
        | "csshiftjis" => "shift_jis",
        "gbk" | "x-gbk" | "gb2312" | "gb_2312" | "gb_2312-80" | "chinese" | "csgb2312"
        | "iso-ir-58" => "gbk",
        "euc-kr" | "korean" | "ks_c_5601-1987" | "ks_c_5601-1989" | "ksc5601" | "ksc_5601"
        | "windows-949" | "csksc56011987" | "iso-ir-149" => "euc-kr",
        "utf-16" | "utf-16le" | "unicode" | "ucs-2" | "csunicode" | "unicodefeff" => "utf-16le",
        "utf-16be" | "unicodefffe" => "utf-16be",
        other => other,
    };
    Some(name.to_string())
}

/// The encoding a `<meta charset>` or `<meta http-equiv=Content-Type content="…; charset=…">` in the document's
/// first bytes names, as written.
fn meta(bytes: &[u8]) -> Option<String> {
    let head = bytes[..bytes.len().min(META_WINDOW)].to_ascii_lowercase();
    let mut at = 0;
    while let Some(i) = find(&head[at..], b"<meta") {
        let start = at + i + b"<meta".len();
        let end = head[start..]
            .iter()
            .position(|&c| c == b'>')
            .map_or(head.len(), |p| start + p);
        let tag = &head[start..end];
        if let Some(c) = find(tag, b"charset") {
            let rest = &tag[c + b"charset".len()..];
            let rest = trim_start(rest);
            if let Some(rest) = rest.strip_prefix(b"=") {
                let rest = trim_start(rest);
                let rest = rest
                    .strip_prefix(b"\"")
                    .or_else(|| rest.strip_prefix(b"'"))
                    .unwrap_or(rest);
                let len = rest
                    .iter()
                    .position(|c| {
                        c.is_ascii_whitespace() || matches!(c, b'"' | b'\'' | b';' | b'>' | b'/')
                    })
                    .unwrap_or(rest.len());
                if len > 0 {
                    return Some(String::from_utf8_lossy(&rest[..len]).into_owned());
                }
            }
        }
        at = end;
    }
    None
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn trim_start(b: &[u8]) -> &[u8] {
    let n = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
    &b[n..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(bytes: &[u8], declared: Option<&str>) -> String {
        detect(bytes, declared, true).0
    }

    /// A byte order mark comes first, then the server's word, then the document's `<meta>`, then the bytes
    /// themselves.
    #[test]
    fn the_encoding_is_decided_as_a_browser_decides_it() {
        let meta = b"<!doctype html><meta charset=\"windows-1254\"><p>\xC7i\xE7ek";
        assert_eq!(
            detect(b"\xEF\xBB\xBFhi", Some("windows-1254"), true),
            ("utf-8".to_string(), 3)
        );
        assert_eq!(
            detect(b"\xFF\xFEh\0", None, true),
            ("utf-16le".to_string(), 2)
        );
        assert_eq!(name(meta, Some("ISO-8859-9")), "windows-1254");
        assert_eq!(name(meta, Some("utf-8")), "utf-8", "the server's word wins");
        assert_eq!(name(meta, None), "windows-1254");
        assert_eq!(
            detect(meta, None, false).0,
            "windows-1252",
            "not HTML: no <meta>, and not UTF-8"
        );
        assert_eq!(name(b"<p>plain words", None), "utf-8");
        assert_eq!(name("<p>Çiçek".as_bytes(), None), "utf-8");
    }

    /// The forms of `<meta>` that name an encoding, in any case, quoted or not.
    #[test]
    fn meta_forms() {
        let of = |html: &str| meta(html.as_bytes());
        assert_eq!(of("<META CHARSET=Shift_JIS>").as_deref(), Some("shift_jis"));
        assert_eq!(of("<meta charset='gbk'/>").as_deref(), Some("gbk"));
        assert_eq!(
            of(r#"<meta http-equiv="Content-Type" content="text/html; charset=iso-8859-9">"#)
                .as_deref(),
            Some("iso-8859-9")
        );
        assert_eq!(
            of(r#"<meta name="viewport" content="width=device-width">"#),
            None
        );
        let late = format!("{}<meta charset=gbk>", " ".repeat(META_WINDOW));
        assert_eq!(of(&late), None, "only the document's first bytes");
        assert_eq!(
            name(b"<meta charset=utf-16><p>x", None),
            "utf-8",
            "a document read as ASCII isn't UTF-16"
        );
    }

    /// Labels are read as the Encoding Standard reads them; what isn't a name is nothing.
    #[test]
    fn labels() {
        assert_eq!(name_of(" Latin1 ").as_deref(), Some("windows-1252"));
        assert_eq!(name_of("\"ISO-8859-9\"").as_deref(), Some("windows-1254"));
        assert_eq!(name_of("UTF8").as_deref(), Some("utf-8"));
        assert_eq!(name_of("koi8-r").as_deref(), Some("koi8-r"));
        assert_eq!(name_of(""), None);
        assert_eq!(name_of("a b"), None);
    }
}

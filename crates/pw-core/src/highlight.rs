//! Colouring for View Source: HTML (with the CSS of its `<style>` and the script of its `<script>`), CSS and
//! JavaScript. One pass over the source, never backtracking, so a large page costs time in proportion to its size;
//! what isn't recognised stays plain text. The result is the source cut into pieces, each with what it is; the
//! caller escapes and wraps them. Joined, the pieces are the source exactly.

/// What a piece of source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// `<`, `</`, a tag's name, `>`, `/>`.
    Tag,
    /// An attribute's name.
    Attr,
    /// An attribute's value, quotes included.
    Value,
    Comment,
    /// `<!doctype html>` and other `<!…>`.
    Doctype,
    /// `&amp;`, `&#39;`.
    Entity,
    Keyword,
    Str,
    Number,
    /// A CSS property's name.
    Property,
    /// A CSS rule's selector.
    Selector,
    /// `@media`, `@import`.
    AtRule,
}

impl Kind {
    /// The class the source view styles it with (`None`: plain).
    pub fn class(self) -> Option<&'static str> {
        Some(match self {
            Kind::Text => return None,
            Kind::Tag => "t",
            Kind::Attr => "a",
            Kind::Value => "v",
            Kind::Comment => "c",
            Kind::Doctype => "d",
            Kind::Entity => "e",
            Kind::Keyword => "k",
            Kind::Str => "s",
            Kind::Number => "n",
            Kind::Property => "p",
            Kind::Selector => "l",
            Kind::AtRule => "r",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Html,
    Css,
    Js,
}

impl Lang {
    /// What a source is, by its address (`.css`, `.js`, `.mjs`, `.json`) or else by its first character.
    pub fn guess(url: &str, source: &str) -> Lang {
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .to_ascii_lowercase();
        let script = path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".json");
        if path.ends_with(".css") {
            Lang::Css
        } else if script || matches!(source.trim_start().chars().next(), Some('{' | '[')) {
            Lang::Js
        } else {
            Lang::Html
        }
    }
}

pub fn highlight(source: &str, lang: Lang) -> Vec<(Kind, &str)> {
    let mut out = Vec::new();
    match lang {
        Lang::Html => html(source, &mut out),
        Lang::Css => css(source, &mut out),
        Lang::Js => js(source, &mut out),
    }
    out
}

fn push<'a>(out: &mut Vec<(Kind, &'a str)>, kind: Kind, s: &'a str) {
    if !s.is_empty() {
        out.push((kind, s));
    }
}

/// The index of `needle` in `hay` from `from`, ASCII case ignored.
fn find_ci(hay: &str, from: usize, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (from..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn html<'a>(s: &'a str, out: &mut Vec<(Kind, &'a str)>) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if s[i..].starts_with("<!--") {
            let end = s[i + 4..].find("-->").map_or(b.len(), |e| i + 4 + e + 3);
            push(out, Kind::Comment, &s[i..end]);
            i = end;
        } else if s[i..].starts_with("<!") || s[i..].starts_with("<?") {
            let end = s[i..].find('>').map_or(b.len(), |e| i + e + 1);
            push(out, Kind::Doctype, &s[i..end]);
            i = end;
        } else if b[i] == b'<'
            && b.get(i + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'/')
        {
            i = tag(s, i, out);
        } else if b[i] == b'&' {
            let len = b[i + 1..]
                .iter()
                .take(32)
                .position(|c| *c == b';')
                .filter(|n| {
                    *n > 0
                        && b[i + 1..i + 1 + n]
                            .iter()
                            .all(|c| c.is_ascii_alphanumeric() || *c == b'#')
                });
            match len {
                Some(n) => {
                    push(out, Kind::Entity, &s[i..i + n + 2]);
                    i += n + 2;
                }
                None => {
                    push(out, Kind::Text, &s[i..i + 1]);
                    i += 1;
                }
            }
        } else {
            let end = b[i..]
                .iter()
                .position(|c| *c == b'<' || *c == b'&')
                .map_or(b.len(), |p| i + p);
            let end = end.max(i + 1);
            push(out, Kind::Text, &s[i..end]);
            i = end;
        }
    }
}

/// A tag from `<` at `start`; a `<script>` or `<style>` takes its content along, coloured as what it is.
/// Answers where it ended.
fn tag<'a>(s: &'a str, start: usize, out: &mut Vec<(Kind, &'a str)>) -> usize {
    let b = s.as_bytes();
    let closing = b.get(start + 1) == Some(&b'/');
    let mut i = start + if closing { 2 } else { 1 };
    let name_end = b[i..]
        .iter()
        .position(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/')
        .map_or(b.len(), |p| i + p);
    push(out, Kind::Tag, &s[start..name_end]);
    let name = s[i..name_end].to_ascii_lowercase();
    i = name_end;
    // Attributes, up to `>`.
    while i < b.len() {
        let c = b[i];
        if c == b'>' {
            push(out, Kind::Tag, &s[i..i + 1]);
            i += 1;
            break;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'>') {
            push(out, Kind::Tag, &s[i..i + 2]);
            return i + 2;
        }
        if c.is_ascii_whitespace() || c == b'/' {
            push(out, Kind::Text, &s[i..i + 1]);
            i += 1;
            continue;
        }
        if c == b'=' {
            push(out, Kind::Text, &s[i..i + 1]);
            i += 1;
            // The value: quoted, or up to a space or `>`.
            let end = match b.get(i) {
                Some(q @ (b'"' | b'\'')) => b[i + 1..]
                    .iter()
                    .position(|c| c == q)
                    .map_or(b.len(), |p| i + 1 + p + 1),
                _ => b[i..]
                    .iter()
                    .position(|c| c.is_ascii_whitespace() || *c == b'>')
                    .map_or(b.len(), |p| i + p),
            };
            push(out, Kind::Value, &s[i..end]);
            i = end;
            continue;
        }
        let end = b[i..]
            .iter()
            .position(|c| c.is_ascii_whitespace() || matches!(c, b'=' | b'>' | b'/'))
            .map_or(b.len(), |p| i + p)
            .max(i + 1);
        push(out, Kind::Attr, &s[i..end]);
        i = end;
    }
    if closing || !matches!(name.as_str(), "script" | "style") {
        return i;
    }
    // The content, up to its closing tag.
    let end = find_ci(s, i, &format!("</{name}")).unwrap_or(b.len());
    let inner = &s[i..end];
    if name == "style" {
        css(inner, out);
    } else {
        js(inner, out);
    }
    end
}

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

fn js<'a>(s: &'a str, out: &mut Vec<(Kind, &'a str)>) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = b[i..]
                .iter()
                .position(|c| *c == b'\n')
                .map_or(b.len(), |p| i + p);
            push(out, Kind::Comment, &s[i..end]);
            i = end;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = s[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
            push(out, Kind::Comment, &s[i..end]);
            i = end;
        } else if matches!(c, b'"' | b'\'' | b'`') {
            let end = string_end(b, i);
            push(out, Kind::Str, &s[i..end]);
            i = end;
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let end = b[i..]
                .iter()
                .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_')))
                .map_or(b.len(), |p| i + p);
            push(out, Kind::Number, &s[i..end]);
            i = end;
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let end = b[i..]
                .iter()
                .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$')))
                .map_or(b.len(), |p| i + p);
            let word = &s[i..end];
            // A property name after a dot is no keyword (`x.default`).
            let after_dot = i > 0 && b[i - 1] == b'.';
            let kind = if !after_dot && JS_KEYWORDS.contains(&word) {
                Kind::Keyword
            } else {
                Kind::Text
            };
            push(out, kind, word);
            i = end;
        } else {
            let end = next_char(s, i);
            push(out, Kind::Text, &s[i..end]);
            i = end;
        }
    }
}

/// Where the string starting with the quote at `i` ends (past its closing quote; a backslash escapes).
fn string_end(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            c if c == q => return j + 1,
            // A plain string doesn't go past its line.
            b'\n' if q != b'`' => return j,
            _ => j += 1,
        }
    }
    b.len()
}

fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(s.len(), |c| i + c.len_utf8())
}

fn css<'a>(s: &'a str, out: &mut Vec<(Kind, &'a str)>) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    // Inside a block, after a property's `:`, until `;` or `}`.
    let mut in_value = false;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = s[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
            push(out, Kind::Comment, &s[i..end]);
            i = end;
        } else if matches!(c, b'"' | b'\'') {
            let end = string_end(b, i);
            push(out, Kind::Str, &s[i..end]);
            i = end;
        } else if c == b'{' {
            depth += 1;
            in_value = false;
            push(out, Kind::Text, &s[i..i + 1]);
            i += 1;
        } else if c == b'}' {
            depth = depth.saturating_sub(1);
            in_value = false;
            push(out, Kind::Text, &s[i..i + 1]);
            i += 1;
        } else if c == b';' {
            in_value = false;
            push(out, Kind::Text, &s[i..i + 1]);
            i += 1;
        } else if c.is_ascii_whitespace() {
            let end = b[i..]
                .iter()
                .position(|c| !c.is_ascii_whitespace())
                .map_or(b.len(), |p| i + p);
            push(out, Kind::Text, &s[i..end]);
            i = end;
        } else if c == b'@' {
            let end = b[i + 1..]
                .iter()
                .position(|c| !(c.is_ascii_alphanumeric() || *c == b'-'))
                .map_or(b.len(), |p| i + 1 + p);
            push(out, Kind::AtRule, &s[i..end]);
            i = end;
        } else if in_value {
            if c.is_ascii_digit()
                || (matches!(c, b'.' | b'-') && b.get(i + 1).is_some_and(u8::is_ascii_digit))
            {
                let end = b[i + 1..]
                    .iter()
                    .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'%')))
                    .map_or(b.len(), |p| i + 1 + p);
                push(out, Kind::Number, &s[i..end]);
                i = end;
            } else if c == b'#' {
                let end = b[i + 1..]
                    .iter()
                    .position(|c| !c.is_ascii_alphanumeric())
                    .map_or(b.len(), |p| i + 1 + p);
                push(out, Kind::Number, &s[i..end]);
                i = end;
            } else {
                let end = b[i..]
                    .iter()
                    .position(|c| {
                        matches!(c, b';' | b'}' | b'"' | b'\'' | b'/')
                            || c.is_ascii_whitespace()
                            || c.is_ascii_digit()
                    })
                    .map_or(b.len(), |p| i + p)
                    .max(next_char(s, i));
                push(out, Kind::Value, &s[i..end]);
                i = end;
            }
        } else {
            // A selector (up to `{`) or, in a block, a property (up to `:`): whichever the statement is, by what
            // comes first after it.
            let ahead = b[i..]
                .iter()
                .position(|c| matches!(c, b'{' | b';' | b'}'))
                .map_or(b.len(), |p| i + p);
            if depth > 0 && b.get(ahead) != Some(&b'{') {
                let colon = b[i..ahead].iter().position(|c| *c == b':').map(|p| i + p);
                match colon {
                    Some(at) => {
                        push(out, Kind::Property, &s[i..at]);
                        push(out, Kind::Text, &s[at..at + 1]);
                        in_value = true;
                        i = at + 1;
                    }
                    None => {
                        push(out, Kind::Text, &s[i..ahead.max(next_char(s, i))]);
                        i = ahead.max(next_char(s, i));
                    }
                }
            } else {
                // Up to the block (comments and strings in a selector stay part of it).
                let end = ahead.max(next_char(s, i));
                push(out, Kind::Selector, &s[i..end]);
                i = end;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(v: &[(Kind, &str)]) -> String {
        v.iter().map(|(_, s)| *s).collect()
    }

    fn of(v: &[(Kind, &str)], kind: Kind) -> Vec<String> {
        v.iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, s)| s.trim().to_string())
            .collect()
    }

    #[test]
    fn html_pieces_join_back_to_the_source() {
        let src = "<!doctype html>\n<html lang=en><!-- note --><p class=\"a b\" hidden>Fish &amp; chips &x</p>\
                   <style>a:hover { color: #f00; margin: 2px }</style>\
                   <script>const x = 'é'; // ok\nif (x) return 1;</script></html>é";
        let v = highlight(src, Lang::Html);
        assert_eq!(joined(&v), src);
        assert_eq!(of(&v, Kind::Doctype), ["<!doctype html>"]);
        assert_eq!(of(&v, Kind::Comment), ["<!-- note -->", "// ok"]);
        assert!(of(&v, Kind::Attr).contains(&"class".to_string()));
        assert!(of(&v, Kind::Value).contains(&"\"a b\"".to_string()));
        assert_eq!(of(&v, Kind::Entity), ["&amp;"]);
        assert_eq!(of(&v, Kind::Selector), ["a:hover"]);
        assert_eq!(of(&v, Kind::Property), ["color", "margin"]);
        assert!(of(&v, Kind::Number).contains(&"#f00".to_string()));
        assert!(of(&v, Kind::Keyword).contains(&"const".to_string()));
        assert_eq!(of(&v, Kind::Str), ["'é'"]);
    }

    #[test]
    fn unfinished_source_still_joins_back() {
        for src in [
            "<p class=\"open",
            "<script>let s = 'x",
            "<!-- open",
            "a { color: red",
            "<",
            "&",
            "<style>",
        ] {
            for lang in [Lang::Html, Lang::Css, Lang::Js] {
                assert_eq!(joined(&highlight(src, lang)), src, "{src:?} as {lang:?}");
            }
        }
    }

    #[test]
    fn a_property_after_a_dot_is_no_keyword() {
        let v = highlight("x.default = new Y()", Lang::Js);
        assert_eq!(of(&v, Kind::Keyword), ["new"]);
    }

    #[test]
    fn the_language_by_address_then_by_content() {
        assert_eq!(Lang::guess("https://a.example/s.css?v=2", ""), Lang::Css);
        assert_eq!(Lang::guess("https://a.example/app.mjs", ""), Lang::Js);
        assert_eq!(
            Lang::guess("https://a.example/api", " {\"a\": 1}"),
            Lang::Js
        );
        assert_eq!(
            Lang::guess("https://a.example/", "<!doctype html>"),
            Lang::Html
        );
    }
}

#[cfg(test)]
mod timing {
    /// Not a check: how long 3 MB of minified script takes (`--ignored --nocapture`, release).
    #[test]
    #[ignore]
    fn three_megabytes_of_script() {
        let unit = "function a(b,c){return b&&c?{x:b[0]+c.y,s:'q\\'s',n:1.5e3}:null}var d=[1,2,3].map(a);/*c*/";
        let src = unit.repeat(3 * 1024 * 1024 / unit.len());
        let t = std::time::Instant::now();
        let pieces = super::highlight(&src, super::Lang::Js).len();
        println!("{} bytes, {pieces} pieces, {:?}", src.len(), t.elapsed());
    }
}

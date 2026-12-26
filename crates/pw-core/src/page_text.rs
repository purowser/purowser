//! A page's text as `tree.read` gives it (Markdown, or plain text): the parts of it that have some words
//! (`find`), and the headings of what a cut left out. Platform-independent, so every host reads alike.

use std::collections::HashSet;

/// A table's header row (with its separator) is shown above a found row only up to this size: a page laid out
/// as one table (a site's navigation bar for a header) would repeat a long one.
const HEADER_MAX: usize = 300;

/// The `##` / `###` headings an outline lists at most, about how many bytes they may take in all (it comes with
/// every cut read), and how long each may be.
pub const OUTLINE_MAX: usize = 30;
pub const OUTLINE_BYTES: usize = 600;
const OUTLINE_HEADING_MAX: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Heading,
    Paragraph,
    Item,
    Row,
    Code,
    /// `: …`, the description of the term (a paragraph) before it.
    Definition,
}

struct Block {
    kind: Kind,
    text: String,
    /// The nearest heading above it (an index into the blocks).
    heading: Option<usize>,
    /// For a row: its table, and the table's header row (with its separator).
    table: usize,
    header: Option<String>,
}

fn is_heading(l: &str) -> bool {
    let hashes = l.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && l[hashes..].starts_with(' ')
}

fn is_item(l: &str) -> bool {
    let t = l.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && t[digits..].starts_with(". ")
}

fn is_fence(l: &str) -> bool {
    l.trim_start().starts_with("```")
}

/// `| --- | :---: |`
fn is_separator(l: &str) -> bool {
    l.starts_with('|') && l.contains("---") && l.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn markdown_blocks(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks: Vec<Block> = Vec::new();
    let mut heading = None;
    let mut tables = 0;
    let push = |blocks: &mut Vec<Block>, kind, text: String, heading, table, header| {
        blocks.push(Block {
            kind,
            text,
            heading,
            table,
            header,
        })
    };
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if l.trim().is_empty() {
            i += 1;
        } else if is_heading(l) {
            push(&mut blocks, Kind::Heading, l.to_string(), heading, 0, None);
            heading = Some(blocks.len() - 1);
            i += 1;
        } else if is_fence(l) {
            let start = i;
            i += 1;
            while i < lines.len() && !is_fence(lines[i]) {
                i += 1;
            }
            i = (i + 1).min(lines.len());
            push(
                &mut blocks,
                Kind::Code,
                lines[start..i].join("\n"),
                heading,
                0,
                None,
            );
        } else if l.starts_with('|') {
            let start = i;
            while i < lines.len() && lines[i].starts_with('|') {
                i += 1;
            }
            let rows = &lines[start..i];
            tables += 1;
            let (header, body) = if rows.len() > 1 && is_separator(rows[1]) {
                (Some(rows[..2].join("\n")), &rows[2..])
            } else {
                (None, rows)
            };
            let header = header.filter(|h| h.len() <= HEADER_MAX);
            for r in body.iter().filter(|r| !is_separator(r)) {
                push(
                    &mut blocks,
                    Kind::Row,
                    r.to_string(),
                    heading,
                    tables,
                    header.clone(),
                );
            }
        } else if is_item(l) {
            let start = i;
            i += 1;
            while i < lines.len()
                && lines[i].starts_with(char::is_whitespace)
                && !lines[i].trim().is_empty()
                && !is_item(lines[i])
            {
                i += 1;
            }
            push(
                &mut blocks,
                Kind::Item,
                lines[start..i].join("\n"),
                heading,
                0,
                None,
            );
        } else {
            let start = i;
            i += 1;
            while i < lines.len()
                && !lines[i].trim().is_empty()
                && !is_heading(lines[i])
                && !lines[i].starts_with('|')
                && !is_item(lines[i])
                && !is_fence(lines[i])
            {
                i += 1;
            }
            let kind = if l.starts_with(": ") {
                Kind::Definition
            } else {
                Kind::Paragraph
            };
            push(
                &mut blocks,
                kind,
                lines[start..i].join("\n"),
                heading,
                0,
                None,
            );
        }
    }
    blocks
}

/// What a reader sees of Markdown: link targets dropped (`[a](url)` → `[a]`), lowercase.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        out.push_str(&rest[..=at]);
        // The target ends at the parenthesis that closes it (Wikipedia's own have parentheses inside).
        let mut depth = 0usize;
        let mut end = rest.len();
        for (j, c) in rest[at + 1..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = at + 1 + j + 1;
                        break;
                    }
                }
                c if c.is_whitespace() && depth == 1 => {
                    // Not a link target after all.
                    end = at + 1;
                    break;
                }
                _ => {}
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    same_marks(&out.to_lowercase())
}

/// Dashes and quotes as one of each: a page's `7-15` is found by `7–15` (a task's text often has the typographer's
/// dash where the page has a hyphen, or the other way), `it's` by `it’s`. For comparing only, never shown.
fn same_marks(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}' => '-',
            '\u{2018}' | '\u{2019}' | '\u{201b}' | '\u{2032}' | '\u{ff07}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201f}' | '\u{2033}' | '\u{ff02}' => '"',
            c => c,
        })
        .collect()
}

/// The words of `find`, lowercase, without quotes or punctuation around them; a plural (`types`) as its singular,
/// so it finds both. Each once.
fn words(find: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in find.split_whitespace() {
        let t = w.trim_matches(|c: char| !c.is_alphanumeric());
        let mut w = same_marks(&if t.is_empty() { w } else { t }.to_lowercase());
        if w.chars().count() > 3 && w.ends_with('s') && !w.ends_with("ss") {
            w.pop();
        }
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// A paragraph found by its words that is longer than this shows only its sentences with them (and the one after
/// each), so a long story that names the word once doesn't come whole.
const LONG_PART: usize = 800;

/// The sentences of `text` with any of `want` (lowercase words), each with the sentence after it; `…` where some
/// were left out. All of it when that leaves out little.
fn sentences_with(text: &str, want: &[String]) -> String {
    let mut sentences: Vec<&str> = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (k, &(at, c)) in chars.iter().enumerate() {
        let next = chars.get(k + 1).map(|&(_, n)| n);
        // A sentence ends at `. `, or run into the next (`war.He`) after a word of three letters or more (`Ph.D.`
        // goes on).
        let word = chars[..k]
            .iter()
            .rev()
            .take_while(|(_, p)| p.is_alphabetic())
            .count();
        if matches!(c, '.' | '!' | '?')
            && next.is_some_and(|n| n.is_whitespace() || (n.is_uppercase() && word >= 3))
        {
            let end = at + c.len_utf8();
            sentences.push(&text[start..end]);
            start = end;
        }
    }
    if start < text.len() {
        sentences.push(&text[start..]);
    }
    let hit: Vec<bool> = sentences
        .iter()
        .map(|s| {
            let p = plain(s);
            want.iter().any(|w| p.contains(w.as_str()))
        })
        .collect();
    let keep: Vec<bool> = (0..sentences.len())
        .map(|i| hit[i] || (i > 0 && hit[i - 1]))
        .collect();
    let kept: usize = sentences
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(s, _)| s.len())
        .sum();
    if kept * 3 > text.len() * 2 {
        return text.to_string();
    }
    let mut out = String::new();
    let mut gap = false;
    for (i, s) in sentences.iter().enumerate() {
        if !keep[i] {
            gap = true;
            continue;
        }
        if gap {
            out.push_str(if out.is_empty() { "… " } else { " … " });
        } else if !out.is_empty() && !s.starts_with(char::is_whitespace) {
            out.push(' ');
        }
        out.push_str(if out.is_empty() || out.ends_with(' ') {
            s.trim_start()
        } else {
            s
        });
        gap = false;
    }
    if gap {
        out.push_str(" …");
    }
    out
}

/// A line of plain text up to this long says little alone (`$406`, `6 nights`): it comes with the lines around it.
const SHORT_LINE: usize = 60;

/// The lines `found` of a plain text, a short one with the line before and the line after it: in plain text each cell
/// and each label is a line of its own, and only its neighbours say what a price or a number is of. What stands together
/// on the page is one piece; pieces have an empty line between them.
fn with_neighbours(lines: &[&str], found: &[usize]) -> String {
    let near = found.iter().flat_map(|&i| {
        let line = lines[i].trim();
        // (A table's row, with tabs, has its cells beside it.)
        let alone = line.chars().count() <= SHORT_LINE && !line.contains('\t');
        let by = usize::from(alone);
        i.saturating_sub(by)..(i + by + 1).min(lines.len())
    });
    let mut out = String::new();
    let mut last = None;
    for i in near {
        if last.is_some_and(|l| i <= l) {
            continue;
        }
        if let Some(l) = last {
            out.push_str(if i == l + 1 { "\n" } else { "\n\n" });
        }
        out.push_str(lines[i]);
        last = Some(i);
    }
    out
}

/// What [`find`] found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Found {
    /// The parts, each under its nearest heading.
    pub text: String,
    /// How many parts had the words (what comes with them, a term or a header row, not counted).
    pub parts: usize,
    /// No part had every word: these are the parts with the most of them.
    pub partial: bool,
    /// Words no part of the page has.
    pub missing: Vec<String>,
}

fn level(heading: &str) -> usize {
    heading.bytes().take_while(|&b| b == b'#').count()
}

/// The parts of `text` (Markdown when `markdown`, else plain text by lines) that have every word of `find`
/// (case-insensitive, a plural also finds the singular; link targets don't count): a paragraph, a list item, a
/// table row (under its header row), a definition (with its term), a code block. A heading (`##` or deeper) that
/// has them brings its whole section, ahead of the other parts. Each part comes under its nearest heading. When
/// no part has every word: the parts with the most of them, and the words the page has nowhere.
pub fn find(text: &str, find: &str, markdown: bool) -> Found {
    let want = words(find);
    if want.is_empty() {
        return Found::default();
    }
    let count = |p: &String| want.iter().filter(|w| p.contains(w.as_str())).count();
    let missing = |plains: &[String]| -> Vec<String> {
        want.iter()
            .filter(|w| !plains.iter().any(|p| p.contains(w.as_str())))
            .cloned()
            .collect()
    };
    if !markdown {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let plains: Vec<String> = lines.iter().map(|l| plain(l)).collect();
        let counts: Vec<usize> = plains.iter().map(count).collect();
        let best = counts.iter().copied().max().unwrap_or(0);
        if best == 0 {
            return Found {
                missing: want,
                ..Found::default()
            };
        }
        let found: Vec<usize> = (0..lines.len()).filter(|&i| counts[i] == best).collect();
        let partial = best < want.len();
        return Found {
            text: with_neighbours(&lines, &found),
            parts: found.len(),
            partial,
            missing: if partial {
                missing(&plains)
            } else {
                Vec::new()
            },
        };
    }
    let blocks = markdown_blocks(text);
    let plains: Vec<String> = blocks.iter().map(|b| plain(&b.text)).collect();
    let counts: Vec<usize> = plains.iter().map(count).collect();
    let best = counts.iter().copied().max().unwrap_or(0);
    if best == 0 {
        return Found {
            missing: want,
            ..Found::default()
        };
    }
    let partial = best < want.len();
    let mut parts = 0;
    // Sections found by their name come first (that's what a heading's name asks for), then the other parts.
    let mut sections: Vec<usize> = Vec::new();
    let mut show: Vec<usize> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if counts[i] != best {
            continue;
        }
        parts += 1;
        match b.kind {
            // A section by its name: all of it, up to the next heading of its level or above. The page's title
            // (`#`) is no such name: its section is the whole page.
            Kind::Heading if !partial && level(&b.text) > 1 => {
                let l = level(&b.text);
                let end = blocks[i + 1..]
                    .iter()
                    .position(|n| n.kind == Kind::Heading && level(&n.text) <= l)
                    .map_or(blocks.len(), |p| i + 1 + p);
                sections.extend(i..end);
            }
            // Otherwise a heading alone says only that there is such a part: show how it starts.
            Kind::Heading if blocks.get(i + 1).is_some_and(|n| n.kind != Kind::Heading) => {
                show.extend([i, i + 1])
            }
            // A term's definition says what it is; a definition needs its term.
            Kind::Definition if i > 0 && blocks[i - 1].kind == Kind::Paragraph => {
                show.extend([i - 1, i])
            }
            Kind::Paragraph
                if blocks
                    .get(i + 1)
                    .is_some_and(|n| n.kind == Kind::Definition) =>
            {
                show.extend([i, i + 1])
            }
            _ => show.push(i),
        }
    }
    let whole: HashSet<usize> = sections.iter().copied().collect();
    let mut chunks: Vec<String> = Vec::new();
    let mut shown = HashSet::new();
    // What was shown last: the heading it was under, the table it was in.
    let mut under: Option<Option<usize>> = None;
    let mut table = None;
    for i in sections.into_iter().chain(show) {
        if !shown.insert(i) {
            continue;
        }
        let b = &blocks[i];
        let h = if b.kind == Kind::Heading {
            Some(i)
        } else {
            b.heading
        };
        if under != Some(h) {
            if let Some(h) = h.filter(|&h| h != i) {
                chunks.push(blocks[h].text.clone());
            }
            under = Some(h);
            table = None;
        }
        if b.kind == Kind::Row {
            if table == Some(b.table)
                && let Some(last) = chunks.last_mut()
            {
                last.push('\n');
                last.push_str(&b.text);
            } else {
                chunks.push(match &b.header {
                    Some(header) => format!("{header}\n{}", b.text),
                    None => b.text.clone(),
                });
                table = Some(b.table);
            }
        } else if b.kind == Kind::Paragraph && !whole.contains(&i) && b.text.len() > LONG_PART {
            chunks.push(sentences_with(&b.text, &want));
            table = None;
        } else {
            chunks.push(b.text.clone());
            table = None;
        }
    }
    Found {
        text: chunks.join("\n\n"),
        parts,
        partial,
        missing: if partial {
            missing(&plains)
        } else {
            Vec::new()
        },
    }
}

/// A PDF as Markdown, from what each of its pages says: a section per page, so what is found says on which page. A page's
/// lines are parted where a sentence ends with its line: a part that is found is then a paragraph, a list's entry or a
/// table, not the page.
pub fn pdf(title: &str, pages: &[String]) -> String {
    let many = if pages.len() == 1 { "" } else { "s" };
    let pictures = pages.iter().all(|p| p.trim().is_empty());
    let mut out = Vec::new();
    if !title.trim().is_empty() {
        out.push(format!("# {}", title.trim()));
    }
    out.push(format!(
        "A PDF, {} page{many}{}.",
        pages.len(),
        if pictures {
            ", all pictures: there is no text to read (a screenshot shows the page in view)"
        } else {
            ""
        }
    ));
    for (i, page) in pages.iter().enumerate().filter(|_| !pictures) {
        out.push(format!("## Page {}", i + 1));
        let lines: Vec<&str> = page
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            out.push("(a picture, no text)".into());
        }
        let ends = |l: &str| {
            l.trim_end_matches(['"', '”', '’', ')', ']'])
                .ends_with(['.', ':', '?', '!'])
        };
        for paragraph in lines.chunk_by(|a, b| !ends(a) || b.starts_with(char::is_lowercase)) {
            out.push(paragraph.join("\n"));
        }
    }
    out.join("\n\n")
}

/// The `##` and `###` headings of Markdown `text` that start at or after byte `from`, without their `#`s and link
/// targets: where the part not shown goes. At most [`OUTLINE_MAX`] of them and about [`OUTLINE_BYTES`] in all,
/// ending with `…` when there are more.
pub fn outline(text: &str, from: usize) -> Vec<String> {
    let mut at = 0;
    let mut bytes = 0;
    let mut out = Vec::new();
    for l in text.split_inclusive('\n') {
        let start = at;
        at += l.len();
        let l = l.trim_end();
        if start < from || !(l.starts_with("## ") || l.starts_with("### ")) {
            continue;
        }
        if out.len() == OUTLINE_MAX || bytes > OUTLINE_BYTES {
            out.push("…".to_string());
            break;
        }
        let mut h = l.trim_start_matches('#').trim().to_string();
        // Link targets out, as a reader sees it: `[Name](url)` → `Name`.
        while let (Some(a), Some(b)) = (h.find("]("), h.find(')')) {
            if b < a {
                break;
            }
            h.replace_range(a + 1..=b, "");
        }
        h = h.replace(['[', ']'], "");
        if h.chars().count() > OUTLINE_HEADING_MAX {
            h = h.chars().take(OUTLINE_HEADING_MAX).collect::<String>() + "…";
        }
        bytes += h.len() + 3;
        out.push(h);
    }
    out
}

/// The longest a window's title gets (characters).
pub const WINDOW_TITLE_CHARS: usize = 60;

/// A window's title for a tab's: the same when short, else its start, cut at a word where one is near, with an
/// ellipsis. The Dock's and the Window menu's entries are as wide as the title: a post's whole text as a page
/// title made them as wide as the screen.
pub fn window_title(title: &str) -> String {
    let title = title.trim();
    if title.chars().count() <= WINDOW_TITLE_CHARS {
        return title.to_string();
    }
    let head: String = title.chars().take(WINDOW_TITLE_CHARS - 1).collect();
    // The last whole word, unless that gives up a third of the room (a long address, a title without spaces).
    let cut = match head.rfind(char::is_whitespace) {
        Some(at) if head[..at].chars().count() >= WINDOW_TITLE_CHARS * 2 / 3 => &head[..at],
        _ => head.as_str(),
    };
    let cut = cut.trim_end_matches(|c: char| c.is_whitespace() || ",;:–—-".contains(c));
    format!("{cut}…")
}

/// A page title with the HTML character references a site left in it decoded, once: `&gt;` in
/// Whether an icon address says it is the one for a color scheme (`favicon-dark.svg`, `icon.png?theme=light`): the
/// word `dark` or `light` on its own in the path or query. An icon a page swaps in for dark mode is its site's icon;
/// one it swaps in for the state of the moment (an unread badge) isn't, and nothing else tells the two apart.
pub fn icon_for_color_scheme(href: &str) -> bool {
    let Some(rest) = href
        .strip_prefix("https://")
        .or_else(|| href.strip_prefix("http://"))
    else {
        return false;
    };
    let after_host = rest.split_once('/').map(|(_, p)| p).unwrap_or_default();
    after_host
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("dark") || w.eq_ignore_ascii_case("light"))
}

/// What a tab shows while its page has no title (still loading, or a page without one): its address, short
/// (`https://www.github.com/a/b/` is `github.com/a/b`), as a person reads it; `None` with no address to show.
pub fn untitled_label(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url == "about:blank" {
        return None;
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.split('#').next().unwrap_or(rest);
    Some(rest.strip_suffix('/').unwrap_or(rest).to_string())
}

/// `document.title` shows as `>`. WebKit decodes a `<title>` element already; a site that sets an escaped string
/// through `document.title` (X puts a post's escaped text there) would otherwise show the codes. Unknown or broken
/// references stay as they are.
pub fn display_title(title: &str) -> String {
    if !title.contains('&') {
        return title.to_string();
    }
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest[1..]
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| {
                let name = &rest[1..1 + end];
                let c = match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    _ => name.strip_prefix('#').and_then(|n| {
                        let code = match n.strip_prefix(['x', 'X']) {
                            Some(hex) => u32::from_str_radix(hex, 16).ok(),
                            None => n.parse::<u32>().ok(),
                        };
                        code.and_then(char::from_u32).filter(|c| !c.is_control())
                    }),
                };
                c.map(|c| (c, end + 2))
            });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dash_or_a_quote_finds_its_other_forms() {
        let text = "Fees\n\nCommercial Van (7-15 seats) $125.00\n\nIt’s open all year.";
        let f = super::find(text, "7–15 seats", false);
        assert_eq!(f.parts, 1, "{}", f.text);
        assert!(
            f.text.contains("7-15"),
            "shown as the page has it: {}",
            f.text
        );
        assert_eq!(super::find(text, "it's open", false).parts, 1);
    }

    #[test]
    fn an_untitled_tab_shows_its_address_short() {
        use super::untitled_label as l;
        assert_eq!(
            l("https://www.github.com/purowser/purowser/").as_deref(),
            Some("github.com/purowser/purowser")
        );
        assert_eq!(l("http://example.com/").as_deref(), Some("example.com"));
        assert_eq!(
            l("https://example.com/search?q=a#top").as_deref(),
            Some("example.com/search?q=a")
        );
        assert_eq!(
            l("file:///Users/x/a.pdf").as_deref(),
            Some("file:///Users/x/a.pdf")
        );
        assert_eq!(l(""), None);
        assert_eq!(l("about:blank"), None);
    }

    #[test]
    fn titles_lose_the_codes_a_site_left_in_them() {
        use super::display_title as d;
        assert_eq!(
            d("Balbalian on X: \"&gt; hey claude &gt; ok\""),
            "Balbalian on X: \"> hey claude > ok\""
        );
        assert_eq!(d("Tom &amp; Jerry &lt;3"), "Tom & Jerry <3");
        assert_eq!(
            d("it&#39;s &#x27;quoted&#x27; &quot;x&quot;"),
            "it's 'quoted' \"x\""
        );
        assert_eq!(d("&amp;gt; once"), "&gt; once", "decoded once only");
        assert_eq!(
            d("AT&T & co; &nosuch; &#0; &#x110000;"),
            "AT&T & co; &nosuch; &#0; &#x110000;"
        );
        assert_eq!(d("plain"), "plain");
        assert_eq!(d("trailing &"), "trailing &");
    }

    use super::*;

    const PAGE: &str = "# Input\n\nIntro about controls.\n\n## Attributes\n\nThe table lists them.\n\n\
        | Attribute | Type(s) | Description |\n| --- | --- | --- |\n| `accept` | `file` | Hint for file types |\n\
        | `multiple` | `email`, `file`, `url` | Whether to allow multiple values |\n\
        | `name` | all | Name of the control |\n\n### Individual attributes\n\n\
        **[`multiple`](https://example.com/multiple)**\n\n: The Boolean attribute lets the user enter several \
        values.\n\n**`name`**\n\n: A string naming the control.\n\n## Methods\n\n- `select()` selects the text\n\
        - `checkValidity()` checks it\n\n```\nconst many = input.multiple;\n```\n";

    fn found(f: &str) -> Found {
        find(PAGE, f, true)
    }

    #[test]
    fn a_long_paragraph_shows_only_its_sentences_with_the_words() {
        let filler = "He wrote many papers on many subjects over the years. ".repeat(20);
        let page = format!(
            "# Ada\n\n**Born:** May 1, 1900 in Town\n\nIn 1900 she was born in Town. Her mother taught. \
             {filler}She died in 1980.\n\nA short note: she was born early.\n"
        );
        let f = find(&page, "born", true);
        assert!(
            f.text.contains("**Born:** May 1, 1900 in Town"),
            "{}",
            f.text
        );
        assert!(
            f.text
                .contains("In 1900 she was born in Town. Her mother taught. …"),
            "{}",
            f.text
        );
        assert!(!f.text.contains("many papers"), "{}", f.text);
        // A short paragraph comes whole.
        assert!(
            f.text.contains("A short note: she was born early."),
            "{}",
            f.text
        );
        // A paragraph whose sentences mostly have the word stays whole too.
        let dense = format!("{}\n", "It was born here. ".repeat(60));
        assert_eq!(find(&dense, "born", true).text.trim(), dense.trim());
    }

    #[test]
    fn a_row_comes_with_its_header_and_heading() {
        let f = found("multiple");
        assert!(
            f.text.starts_with(
                "## Attributes\n\n| Attribute | Type(s) | Description |\n| --- | --- | --- |\n| `multiple` |"
            ),
            "{}",
            f.text
        );
        assert!(!f.text.contains("`accept`"), "{}", f.text);
        // The term (its link target doesn't count) with its definition, under its own heading; the code block.
        assert!(
            f.text.contains(
                "### Individual attributes\n\n**[`multiple`](https://example.com/multiple)**\n\n: The Boolean"
            ),
            "{}",
            f.text
        );
        assert!(
            f.text.contains("const many = input.multiple;"),
            "{}",
            f.text
        );
        assert_eq!((f.parts, f.partial), (3, false), "{}", f.text);
    }

    #[test]
    fn every_word_must_be_there_or_the_most_of_them() {
        let f = found("\"multiple\" email");
        assert_eq!(f.parts, 1, "{}", f.text);
        assert!(f.text.contains("`url`"), "{}", f.text);
        // No part has both: the parts with the most of them, and the word the page lacks.
        let f = found("multiple nowhere");
        assert!(f.partial && f.parts == 3, "{f:?}");
        assert_eq!(f.missing, ["nowhere"]);
        assert_eq!(
            found("nowhere"),
            Found {
                missing: vec!["nowhere".into()],
                ..Found::default()
            }
        );
        assert_eq!(found("  "), Found::default());
        // A plural finds the singular.
        assert!(found("selects controls").parts > 0);
    }

    #[test]
    fn link_targets_dont_count() {
        // `example.com` is only in a link target.
        assert_eq!(found("example").parts, 0);
        assert_eq!(
            plain("[Cairo](https://en.wikipedia.org/wiki/Cairo_(graphics)) and more"),
            "[cairo] and more"
        );
        assert_eq!(plain("a ](not a link) b"), "a ](not a link) b");
    }

    #[test]
    fn a_definition_brings_its_term_and_rows_share_a_header() {
        let f = found("string naming");
        assert!(
            f.text
                .contains("**`name`**\n\n: A string naming the control."),
            "{}",
            f.text
        );
        let f = found("whether");
        assert_eq!(f.text.matches("| Attribute |").count(), 1, "{}", f.text);
    }

    #[test]
    fn a_heading_brings_its_section() {
        // `## Attributes` up to `## Methods`, its subsection too (found again there: shown once).
        let f = found("attributes");
        assert!(
            f.text
                .starts_with("## Attributes\n\nThe table lists them.\n\n| Attribute |"),
            "{}",
            f.text
        );
        assert!(f.text.contains("| `name` | all |"), "{}", f.text);
        assert!(
            f.text.contains(": A string naming the control."),
            "{}",
            f.text
        );
        assert!(!f.text.contains("Methods"), "{}", f.text);
        assert_eq!(
            f.text.matches("### Individual attributes").count(),
            1,
            "{}",
            f.text
        );
        // Sections first, then the other parts.
        let f = found("individual");
        assert!(
            f.text
                .starts_with("### Individual attributes\n\n**[`multiple`]"),
            "{}",
            f.text
        );
        // The page's title is no section: it comes with how the page starts, not all of it.
        let f = found("input");
        assert!(
            f.text.starts_with("# Input\n\nIntro about controls."),
            "{}",
            f.text
        );
        assert!(!f.text.contains("The table lists them"), "{}", f.text);
        // Items, under their heading.
        let f = found("checks");
        assert_eq!(
            (f.text.as_str(), f.parts),
            ("## Methods\n\n- `checkValidity()` checks it", 1)
        );
    }

    #[test]
    fn plain_text_by_lines() {
        let text = "Name\tTypes\nmultiple\temail, file\nname\tall\n";
        let f = find(text, "Multiple", false);
        assert_eq!((f.text.as_str(), f.parts), ("multiple\temail, file", 1));
    }

    #[test]
    fn a_short_line_of_plain_text_comes_with_its_neighbours() {
        let long = format!("A flat for $90 {}", "with a view of the sea ".repeat(4));
        let text = format!(
            "Homes\n\nFlat by the tower\n$406\nfor 5 nights\nRated 4.9\nRoom\n$268\n$20 off\nWas dearer\n\n\
             Notes\n{long}\nEnd\n$1"
        );
        let f = find(&text, "$", false);
        let long = long.trim_end();
        assert_eq!(f.parts, 5);
        assert_eq!(
            f.text.lines().map(str::trim_end).collect::<Vec<_>>(),
            [
                "Flat by the tower",
                "$406",
                "for 5 nights",
                "",
                "Room",
                "$268",
                "$20 off",
                "Was dearer",
                "",
                long,
                "End",
                "$1"
            ]
        );
    }

    #[test]
    fn a_window_title_is_short() {
        assert_eq!(window_title("Short title"), "Short title");
        assert_eq!(window_title("  padded  "), "padded");
        assert_eq!(window_title(""), "");
        let sixty = "A title that is exactly sixty characters long, not one more!";
        assert_eq!(sixty.chars().count(), WINDOW_TITLE_CHARS);
        assert_eq!(window_title(sixty), sixty);
        // Cut at a word, without the comma it ended on.
        let post = "Ann on X: \"Get started with events! Just merged support, thank you all, and a lab is at \
                    the address below.\" / X";
        assert_eq!(
            window_title(post),
            "Ann on X: \"Get started with events! Just merged support…"
        );
        // No word to cut at: as much as fits.
        let address =
            "https://example.com/a/very/long/path/that/has/no/spaces/at/all/and/goes/on/and/on";
        let cut = window_title(address);
        assert_eq!(
            cut,
            "https://example.com/a/very/long/path/that/has/no/spaces/at/…"
        );
        assert_eq!(cut.chars().count(), WINDOW_TITLE_CHARS);
        // Characters, not bytes.
        let wide = "ö".repeat(100);
        assert_eq!(window_title(&wide).chars().count(), WINDOW_TITLE_CHARS);
    }

    #[test]
    fn outline_after_a_cut() {
        let cut = PAGE.find("The table").unwrap();
        assert_eq!(outline(PAGE, cut), ["Individual attributes", "Methods"]);
        assert_eq!(
            outline(PAGE, 0),
            ["Attributes", "Individual attributes", "Methods"]
        );
        assert_eq!(
            outline("## [`<input>`](https://x/y) types\n", 0),
            ["`<input>` types"]
        );
        // Bounded: a long page's outline ends with `…`.
        let long: String = (0..100)
            .map(|i| format!("## Section number {i}\n\ntext\n\n"))
            .collect();
        let o = outline(&long, 0);
        assert_eq!(o.last().map(String::as_str), Some("…"));
        assert!(o.join(" · ").len() < OUTLINE_BYTES + 100, "{o:?}");
    }

    #[test]
    fn icons_for_a_color_scheme() {
        for yes in [
            "https://example.com/favicons/favicon-dark.svg",
            "https://example.com/icon.png?theme=light",
            "http://example.com/Dark/icon.ico",
            "https://example.com/favicon_dark_32.png",
        ] {
            assert!(icon_for_color_scheme(yes), "{yes}");
        }
        for no in [
            "https://example.com/favicon.ico",
            "https://example.com/icon-pip.3.ico",
            "https://example.com/highlight/darkroom.png",
            "https://dark.example.com/favicon.ico",
            "data:image/png;base64,darkAAAA",
            "",
        ] {
            assert!(!icon_for_color_scheme(no), "{no}");
        }
    }

    /// A PDF's pages are its sections, a page's paragraphs its parts, and what is found says on which page.
    #[test]
    fn a_pdf_reads_page_by_page() {
        let pages = [
            "Report 2025\nRevenue grew in all\nthree regions. Costs fell.\nTable 1. Sales:\nNorth 12\nSouth 30".to_string(),
            "  \n".to_string(),
            "Outlook\nWe expect 40 (see page 1).\nNothing else.".to_string(),
        ];
        let text = pdf("Annual report", &pages);
        assert_eq!(
            text,
            "# Annual report\n\nA PDF, 3 pages.\n\n## Page 1\n\nReport 2025\nRevenue grew in all\nthree regions. Costs \
             fell.\n\nTable 1. Sales:\n\nNorth 12\nSouth 30\n\n## Page 2\n\n(a picture, no text)\n\n## Page 3\n\n\
             Outlook\nWe expect 40 (see page 1).\n\nNothing else."
        );
        let found = find(&text, "south", true);
        assert_eq!(found.text, "## Page 1\n\nNorth 12\nSouth 30");
        // A page by its number.
        let found = find(&text, "page 3", true);
        assert!(
            found.text.contains("Outlook") && found.text.contains("Nothing else."),
            "{}",
            found.text
        );
        assert_eq!(outline(&text, 0), ["Page 1", "Page 2", "Page 3"]);
        // One of pictures alone says so.
        assert_eq!(
            pdf(" ", &[String::new()]),
            "A PDF, 1 page, all pictures: there is no text to read (a screenshot shows the page in view)."
        );
    }
}

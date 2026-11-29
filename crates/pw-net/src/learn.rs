//! Where a page's data came from (D-35; prototyped): with no rules for any site, the values a page
//! showed are looked up in the session's captured JSON responses. The response that holds them is the data source;
//! from it come the item list's path, the fields shown, the caller's inputs as parameters of the request, the
//! pagination cursor, and the headers the page computes for every request (which make a replay fail).
//!
//! Works on exchanges as agents see them (D-39): the template it returns holds placeholders, never secrets.

use std::collections::BTreeMap;

use pw_protocol::net::{Exchange, Header};
use serde_json::Value;

/// A data request found for a page.
#[derive(Debug, Clone, PartialEq)]
pub struct DataSource {
    pub exchange: u64,
    pub method: String,
    /// The request URL with `{name}` where an input was.
    pub url: String,
    /// Credentials as placeholders, as the agent saw them.
    pub headers: Vec<Header>,
    /// The request body with `{name}` where an input was.
    pub body: Option<String>,
    /// Dotted path of the item list.
    pub list: String,
    /// Field name → dotted path inside an item: where the shown values sit.
    pub fields: BTreeMap<String, String>,
    /// `(query parameter, dotted response path)` when the next request sends back a value of this response.
    pub cursor: Option<(String, String)>,
    /// Headers whose value changes on every request to this endpoint: the page computes them.
    pub volatile: Vec<String>,
    /// `fields` are relative to an object nested in each entry (their common root), and any such object in an entry
    /// is an item (threads, quoted posts).
    pub deep: bool,
    /// How many shown values the response holds.
    pub matched: usize,
}

type Paths = Vec<Vec<Seg>>;

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Seg {
    Key(String),
    Index(usize),
}

fn scalars(v: &Value, path: &mut Vec<Seg>, out: &mut Vec<(Vec<Seg>, String)>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                path.push(Seg::Key(k.clone()));
                scalars(x, path, out);
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(Seg::Index(i));
                scalars(x, path, out);
                path.pop();
            }
        }
        Value::String(s) => out.push((path.clone(), s.clone())),
        Value::Number(n) => out.push((path.clone(), n.to_string())),
        _ => {}
    }
}

fn dotted(path: &[Seg]) -> String {
    path.iter()
        .map(|s| match s {
            Seg::Key(k) => k.clone(),
            Seg::Index(i) => i.to_string(),
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn body_json(e: &Exchange) -> Option<Value> {
    let text = e.response_body.as_ref()?.text.as_ref()?;
    serde_json::from_str(text).ok()
}

/// `(scheme://host, path)` of a URL, for grouping requests to the same endpoint.
fn endpoint(url: &str) -> (&str, &str) {
    let no_query = url.split(['?', '#']).next().unwrap_or(url);
    match no_query.split_once("://") {
        Some((_, rest)) => match rest.find('/') {
            Some(i) => (&no_query[..no_query.len() - rest.len() + i], &rest[i..]),
            None => (no_query, "/"),
        },
        None => (no_query, ""),
    }
}

fn query(url: &str) -> Vec<(String, String)> {
    let q = url.split_once('?').map_or("", |(_, q)| q);
    let q = q.split('#').next().unwrap_or("");
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (p.to_string(), String::new()),
        })
        .collect()
}

/// Finds the data source of a page's content. `exchanges`: the page's requests with bodies (agent view);
/// `shown`: values the page shows (its text lines, link names); `inputs`: the caller's values that went into this
/// run (`user` → `alice`), which become `{user}` in the template. `None` when no response holds at least 3 shown
/// values (the page was rendered on the server, or its data isn't JSON).
pub fn find_data_source(
    exchanges: &[Exchange],
    shown: &[String],
    inputs: &BTreeMap<String, String>,
    examples: &[String],
) -> Option<DataSource> {
    // The caller's examples (values it read and used, e.g. the post it was looking for) settle which response and
    // which list: busy pages list many things (on X: a trends panel matched more than the posts).
    let examples: std::collections::BTreeSet<String> = examples
        .iter()
        .map(|v| norm(v))
        .filter(|n| !n.is_empty())
        .collect();
    let wanted: BTreeMap<String, &String> = shown
        .iter()
        .chain(examples.iter())
        .map(|v| (norm(v), v))
        .filter(|(n, _)| n.chars().count() >= 4 || examples.contains(n))
        .collect();
    // A response, and every path of each shown value it holds (a value may be in several places: a pinned post is
    // in the timeline too), the examples' apart.
    let mut candidates: Vec<(&Exchange, Vec<Paths>, Vec<Paths>)> = vec![];
    for e in exchanges {
        let Some(data) = body_json(e) else { continue };
        let mut all = vec![];
        scalars(&data, &mut vec![], &mut all);
        let mut at: BTreeMap<String, Paths> = BTreeMap::new();
        for (path, value) in all {
            let n = norm(&value);
            if wanted.contains_key(&n) {
                at.entry(n).or_default().push(path);
            }
        }
        if !examples.iter().all(|x| at.contains_key(x)) {
            continue;
        }
        let along: Vec<Paths> = examples.iter().filter_map(|x| at.get(x).cloned()).collect();
        let paths: Vec<Paths> = at.into_values().collect();
        if paths.len() >= 3 || !along.is_empty() {
            candidates.push((e, paths, along));
        }
    }
    // The source is the response whose list of items holds the most shown values: a response can hold many shown
    // values without listing them (a profile's name), or list a few things the page shows on the side (trends).
    candidates
        .into_iter()
        .filter_map(|(e, paths, along)| from_candidate(exchanges, e, paths, &along, inputs))
        .enumerate()
        // On a tie the earlier request: a feed's first page rather than its next.
        .max_by_key(|(i, s)| (s.matched, std::cmp::Reverse(*i)))
        .map(|(_, s)| s)
}

/// Whether `p` is inside an item of the list at `prefix`.
fn in_list(p: &[Seg], prefix: &[Seg]) -> bool {
    p.len() > prefix.len() + 1
        && p[..prefix.len()] == *prefix
        && matches!(p[prefix.len()], Seg::Index(_))
}

/// The data source `e` makes, from the paths of the shown values it holds (all of each value's); `None` without a
/// list of items. `along`: paths of the caller's examples; the list must hold each of them.
fn from_candidate(
    exchanges: &[Exchange],
    e: &Exchange,
    all: Vec<Paths>,
    along: &[Paths],
    inputs: &BTreeMap<String, String>,
) -> Option<DataSource> {
    // The item list: of every array along the matched paths, the one holding the most distinct matched items (the
    // deeper one on a tie). Feeds mix lists (a pinned post apart from the timeline, on X): the biggest wins.
    let mut items: BTreeMap<Vec<Seg>, std::collections::BTreeSet<usize>> = BTreeMap::new();
    for p in all.iter().flatten() {
        for (i, seg) in p.iter().enumerate() {
            if let Seg::Index(n) = seg {
                items.entry(p[..i].to_vec()).or_default().insert(*n);
            }
        }
    }
    if !along.is_empty() {
        items.retain(|prefix, _| along.iter().all(|x| x.iter().any(|p| in_list(p, prefix))));
    }
    let (prefix, count) = items
        .into_iter()
        .map(|(prefix, set)| (prefix, set.len()))
        .max_by_key(|(prefix, n)| (*n, prefix.len()))?;
    // A list needs two items to be one, unless the caller's example says which item it is about.
    if count < 2 && along.is_empty() {
        return None;
    }
    // Per value, its shortest path in the list (`author` rather than a highlighted copy of it).
    let shortest = |ps: &Paths| -> Option<Vec<Seg>> {
        ps.iter()
            .filter(|p| in_list(p, &prefix))
            .min_by_key(|p| p.len())
            .cloned()
    };
    let paths: Paths = all.iter().filter_map(shortest).collect();
    let along: Paths = along.iter().filter_map(shortest).collect();
    // Fields: paths (inside an item) that at least half the matched items share; a list mixes kinds of entries, and
    // a path only one of them has is noise.
    let mut items_with: BTreeMap<Vec<Seg>, std::collections::BTreeSet<usize>> = BTreeMap::new();
    for p in &paths {
        if let (true, Some(Seg::Index(n))) = (
            p.len() > prefix.len() + 1 && p[..prefix.len()] == prefix[..],
            p.get(prefix.len()),
        ) {
            items_with
                .entry(p[prefix.len() + 1..].to_vec())
                .or_default()
                .insert(*n);
        }
    }
    // The examples' own fields always count: they are what the caller is after.
    let example_field = |rel: &[Seg]| {
        along.iter().any(|x| {
            x.len() > prefix.len() + 1
                && x[..prefix.len()] == prefix[..]
                && x[prefix.len() + 1..] == *rel
        })
    };
    // A field half the matched items share, or one matched in three items or more: a value every entry repeats (a
    // profile's handle) inflates the count, while ids match only in the items the page drew (on X).
    let common = |rel: &[Seg]| {
        example_field(rel)
            || items_with
                .get(rel)
                .is_some_and(|s| s.len() >= 3 || s.len() * 2 >= count.max(2))
    };
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    // Shortest paths first: plain fields get the plain names.
    let mut by_length: Vec<&Vec<Seg>> = paths
        .iter()
        .filter(|p| p.len() > prefix.len() + 1 && common(&p[prefix.len() + 1..]))
        .collect();
    by_length.sort_by_key(|p| (p.len(), dotted(p)));
    for p in by_length {
        if p.len() > prefix.len() + 1 && p[..prefix.len()] == prefix[..] {
            let rel = dotted(&p[prefix.len() + 1..]);
            if fields.values().any(|v| *v == rel) {
                continue;
            }
            // Named by its last key, or by its whole path when that name is taken.
            let name = match p.last() {
                Some(Seg::Key(k)) if !fields.contains_key(k) => k.clone(),
                _ => rel.clone(),
            };
            fields.entry(name).or_insert(rel);
        }
    }
    if fields.is_empty() {
        return None;
    }
    // Their common root inside an entry (keys only): an entry's object that may sit elsewhere in other entries. The
    // examples' fields set it, when there are examples; other fields outside it are another kind of entry's.
    let rel_of = |x: &Vec<Seg>| dotted(&x[prefix.len() + 1..]);
    let of_examples: Vec<String> = along.iter().map(rel_of).collect();
    let split: Vec<Vec<&str>> = if of_examples.is_empty() {
        fields.values().map(|v| v.split('.').collect()).collect()
    } else {
        of_examples.iter().map(|v| v.split('.').collect()).collect()
    };
    let mut root: Vec<&str> = vec![];
    'root: for i in 0.. {
        let Some(first) = split[0].get(i) else { break };
        if first.parse::<usize>().is_ok()
            || split.iter().any(|f| f.len() <= i + 1 || f[i] != *first)
        {
            break 'root;
        }
        root.push(first);
    }
    // Keep two keys under the root so that an item is recognised by more than one key name.
    while !root.is_empty() && split.iter().any(|f| f.len() < root.len() + 2) {
        root.pop();
    }
    let root: Vec<String> = root.into_iter().map(String::from).collect();
    let deep = !root.is_empty();
    if deep {
        let cut = root.len();
        fields = fields
            .into_iter()
            .filter(|(_, v)| {
                let f: Vec<&str> = v.split('.').collect();
                f.len() > cut && f.iter().zip(&root).all(|(a, b)| a == b)
            })
            .map(|(k, v)| (k, v.split('.').skip(cut).collect::<Vec<_>>().join(".")))
            .collect();
    }
    let matched = paths
        .iter()
        .filter(|p| p.len() > prefix.len() && p[..prefix.len()] == prefix[..])
        .count();

    // The request as a template: inputs found in the URL or the body become parameters.
    let mut url = e.summary.url.clone();
    let mut body = e.request_body.as_ref().and_then(|b| b.text.clone());
    for (name, value) in inputs.iter().filter(|(_, v)| !v.is_empty()) {
        let (head, q) = url.split_once('?').unwrap_or((&url, ""));
        let head = head
            .split('/')
            .map(|seg| {
                if seg == value {
                    format!("{{{name}}}")
                } else {
                    seg.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        let q = q
            .split('&')
            .map(|p| match p.split_once('=') {
                Some((k, v)) if v == value => format!("{k}={{{name}}}"),
                _ => p.to_string(),
            })
            .collect::<Vec<_>>()
            .join("&");
        url = if q.is_empty() {
            head
        } else {
            format!("{head}?{q}")
        };
        if let Some(b) = body.as_mut() {
            *b = b.replace(value.as_str(), &format!("{{{name}}}"));
        }
    }
    let headers = e
        .request_headers
        .iter()
        .filter(|h| h.value.contains("⟦pw:"))
        .cloned()
        .collect();

    // Pagination: a response value the next request to the same endpoint sends back in a query field that changed.
    let same: Vec<&Exchange> = exchanges
        .iter()
        .filter(|x| endpoint(&x.summary.url) == endpoint(&e.summary.url) && body_json(x).is_some())
        .collect();
    let mut cursor = None;
    'pages: for pair in same.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let before: BTreeMap<String, String> = query(&a.summary.url).into_iter().collect();
        let changed: Vec<(String, String)> = query(&b.summary.url)
            .into_iter()
            .filter(|(k, v)| !v.is_empty() && before.get(k) != Some(v))
            .collect();
        let mut all = vec![];
        scalars(&body_json(a)?, &mut vec![], &mut all);
        for (path, value) in all {
            if path.len() > prefix.len() && path[..prefix.len()] == prefix[..] && !prefix.is_empty()
            {
                continue;
            }
            if let Some((k, _)) = changed.iter().find(|(_, v)| *v == value) {
                cursor = Some((k.clone(), dotted(&path)));
                break 'pages;
            }
        }
    }

    // Headers that differ on every request to the endpoint.
    let mut values: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for x in &same {
        for h in &x.request_headers {
            values
                .entry(h.name.to_ascii_lowercase())
                .or_default()
                .push(&h.value);
        }
    }
    let volatile = values
        .into_iter()
        .filter(|(_, vs)| {
            let distinct: std::collections::BTreeSet<&&str> = vs.iter().collect();
            vs.len() >= 2 && distinct.len() == vs.len()
        })
        .map(|(n, _)| n)
        .collect();

    Some(DataSource {
        exchange: e.summary.id,
        method: e.summary.method.clone(),
        url,
        headers,
        body,
        list: dotted(&prefix),
        fields,
        cursor,
        volatile,
        deep,
        matched,
    })
}

#[cfg(test)]
mod tests {
    use pw_protocol::net::{Body, ExchangeState, ExchangeSummary};

    use super::*;

    fn exchange(id: u64, url: &str, headers: &[(&str, &str)], body: &str) -> Exchange {
        Exchange {
            summary: ExchangeSummary {
                id,
                ts: 0,
                method: "GET".into(),
                url: url.into(),
                state: ExchangeState::Done,
                status: Some(200),
                duration_ms: None,
                size: None,
                page: None,
                action: None,
                resource: None,
                decrypted: true,
                rule: None,
            },
            request_headers: headers.iter().map(|(n, v)| Header::new(*n, *v)).collect(),
            request_body: None,
            response_headers: vec![],
            response_body: Some(Body {
                size: body.len() as u64,
                text: Some(body.into()),
                base64: None,
                truncated: false,
            }),
            error: None,
            ws: None,
            replay_of: None,
        }
    }

    fn feed(start: usize, next: &str) -> String {
        let items: Vec<String> = (start..start + 3)
            .map(|i| format!(r#"{{"id":"{i}","text":"post number {i}","author":"alice"}}"#))
            .collect();
        format!(
            r#"{{"data":{{"user":{{"timeline":{{"items":[{}],"next_cursor":"{next}"}}}}}}}}"#,
            items.join(",")
        )
    }

    #[test]
    fn finds_the_feed_request_its_shape_parameters_and_cursor() {
        let auth = ("Authorization", "⟦pw:header:https://f.test:authorization⟧");
        let exchanges = vec![
            exchange(1, "https://f.test/alice", &[], "<html>"),
            exchange(
                2,
                "https://f.test/api/config",
                &[],
                r#"{"theme":"dark","flags":[1,2]}"#,
            ),
            exchange(
                3,
                "https://f.test/api/users/alice/posts?count=3&cursor=",
                &[auth, ("x-tx", "a1")],
                &feed(0, "3"),
            ),
            exchange(
                4,
                "https://f.test/api/users/alice/posts?count=3&cursor=3",
                &[auth, ("x-tx", "b2")],
                &feed(3, ""),
            ),
        ];
        let shown: Vec<String> = (0..6)
            .map(|i| format!("post number {i}"))
            .chain(["alice".into()])
            .collect();
        let inputs = BTreeMap::from([("user".to_string(), "alice".to_string())]);
        let s = find_data_source(&exchanges, &shown, &inputs, &[]).unwrap();
        assert_eq!(s.exchange, 3);
        assert_eq!(
            s.url,
            "https://f.test/api/users/{user}/posts?count=3&cursor="
        );
        assert_eq!(s.list, "data.user.timeline.items");
        assert_eq!(s.fields.get("text").map(String::as_str), Some("text"));
        assert_eq!(
            s.cursor,
            Some(("cursor".into(), "data.user.timeline.next_cursor".into()))
        );
        assert_eq!(s.volatile, vec!["x-tx".to_string()]);
        assert_eq!(s.headers.len(), 1, "only placeholders are kept");
    }

    #[test]
    fn fields_prefer_the_plain_copy_and_keep_distinct_names() {
        let hit = |i: usize| {
            format!(
                r#"{{"title":"story {i}","author":"writer{i}","_highlightResult":{{"title":{{"value":"<em>story</em> {i}"}},"author":{{"value":"writer{i}"}}}},"meta":{{"author":"editor{i}"}}}}"#
            )
        };
        let body = format!(
            r#"{{"hits":[{}]}}"#,
            (0..3).map(hit).collect::<Vec<_>>().join(",")
        );
        let e = exchange(1, "https://s.test/q", &[], &body);
        let shown: Vec<String> = (0..3)
            .flat_map(|i| {
                [
                    format!("story {i}"),
                    format!("writer{i}"),
                    format!("editor{i}"),
                ]
            })
            .collect();
        let s = find_data_source(&[e], &shown, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(s.list, "hits");
        assert_eq!(s.fields.get("title").map(String::as_str), Some("title"));
        assert_eq!(
            s.fields.get("author").map(String::as_str),
            Some("author"),
            "{:?}",
            s.fields
        );
        assert_eq!(
            s.fields.get("meta.author").map(String::as_str),
            Some("meta.author"),
            "{:?}",
            s.fields
        );
    }

    #[test]
    fn the_list_holding_most_items_wins_over_a_pinned_one() {
        // X-like: a pinned post in one instruction, the timeline's posts in another's entries.
        let entry = |i: usize| {
            format!(
                r#"{{"content":{{"tweet":{{"legacy":{{"full_text":"timeline post {i}","id_str":"{i}"}}}}}}}}"#
            )
        };
        let body = format!(
            r#"{{"data":{{"instructions":[{{"type":"Clear"}},{{"type":"Pin","entry":{{"content":{{"tweet":{{"legacy":{{"full_text":"pinned post","id_str":"99"}}}}}}}}}},{{"type":"Add","entries":[{}]}}]}}}}"#,
            (0..4).map(entry).collect::<Vec<_>>().join(",")
        );
        let e = exchange(1, "https://x.test/api/timeline", &[], &body);
        let shown: Vec<String> = (0..4)
            .map(|i| format!("timeline post {i}"))
            .chain(["pinned post".into()])
            .collect();
        let s = find_data_source(&[e], &shown, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(s.list, "data.instructions.2.entries");
        assert_eq!(
            s.fields.get("full_text").map(String::as_str),
            Some("legacy.full_text")
        );
        assert!(
            s.deep,
            "fields are relative to the post object, wherever an entry holds it"
        );
        assert_eq!(s.matched, 4);
    }

    #[test]
    fn fields_are_relative_to_the_item_object_so_threads_in_an_entry_count() {
        // A feed entry holds one post; a thread entry holds several, deeper. The runner finds them by the fields
        // relative to the post object.
        let post = |t: &str, id: &str| {
            format!(r#"{{"result":{{"rest_id":"{id}","legacy":{{"full_text":"{t}"}}}}}}"#)
        };
        let single =
            |t: &str, id: &str| format!(r#"{{"content":{{"item":{{"posts":{}}}}}}}"#, post(t, id));
        let body = format!(
            r#"{{"entries":[{},{},{},{{"content":{{"items":[{{"item":{{"posts":{}}}}},{{"item":{{"posts":{}}}}}]}}}}]}}"#,
            single("post one", "1001"),
            single("post two", "1002"),
            single("post three", "1003"),
            post("thread start", "1004"),
            post("thread reply", "1005")
        );
        let e = exchange(1, "https://x.test/feed", &[], &body);
        let shown: Vec<String> = ["post one", "post two", "post three", "1001", "1002", "1003"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let s = find_data_source(&[e], &shown, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(s.list, "entries");
        assert!(s.deep);
        assert_eq!(
            s.fields.get("full_text").map(String::as_str),
            Some("result.legacy.full_text")
        );
        assert_eq!(
            s.fields.get("rest_id").map(String::as_str),
            Some("result.rest_id")
        );
    }

    #[test]
    fn an_example_also_shown_apart_still_picks_the_list_holding_it() {
        // The pinned post is in the timeline too, and its id is shorter outside it; a "show more" footer is another
        // kind of entry.
        let post = |t: &str, id: &str| {
            format!(
                r#"{{"content":{{"post":{{"result":{{"rest_id":"{id}","legacy":{{"full_text":"{t}"}}}}}}}}}}"#
            )
        };
        let footer = r#"{"content":{"footer":{"text":"Show more posts"}}}"#;
        let body = format!(
            r#"{{"pin":{{"id":"2001","entry":{}}},"entries":[{},{},{},{footer},{footer},{footer}]}}"#,
            post("pinned post", "2001"),
            post("pinned post", "2001"),
            post("second post", "2002"),
            post("third post", "2003")
        );
        let e = exchange(1, "https://x.test/feed", &[], &body);
        let shown: Vec<String> = ["second post", "third post", "Show more posts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let s = find_data_source(
            &[e],
            &shown,
            &BTreeMap::new(),
            &["pinned post".into(), "2001".into()],
        )
        .unwrap();
        assert_eq!(s.list, "entries");
        assert_eq!(
            s.fields.get("full_text").map(String::as_str),
            Some("result.legacy.full_text")
        );
        assert_eq!(
            s.fields.get("rest_id").map(String::as_str),
            Some("result.rest_id")
        );
        assert!(!s.fields.contains_key("text"), "{:?}", s.fields);
    }

    #[test]
    fn an_example_picks_the_list_it_is_in() {
        // A trends panel matching more shown values than the posts; the example (the post looked for) decides.
        let trends = r#"{"trends":[{"name":"trend one"},{"name":"trend two"},{"name":"trend three"},{"name":"trend four"}]}"#;
        let posts =
            r#"{"timeline":[{"text":"post alpha","id":"1"},{"text":"the post I want","id":"2"}]}"#;
        let ex = vec![
            exchange(1, "https://x.test/trends", &[], trends),
            exchange(2, "https://x.test/posts", &[], posts),
        ];
        let shown: Vec<String> = [
            "trend one",
            "trend two",
            "trend three",
            "trend four",
            "post alpha",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let guess = find_data_source(&ex, &shown, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(guess.exchange, 1, "without an example the busier list wins");
        let s =
            find_data_source(&ex, &shown, &BTreeMap::new(), &["the post I want".into()]).unwrap();
        assert_eq!((s.exchange, s.list.as_str()), (2, "timeline"));
        assert_eq!(s.fields.get("text").map(String::as_str), Some("text"));
    }

    #[test]
    fn an_example_alone_is_enough() {
        // The page showed only the post looked for (a virtualized feed): no other shown value in the list.
        let posts = r#"{"timeline":[{"text":"other post","id":"1"},{"text":"the post I want","id":"2"},{"text":"third","id":"3"}]}"#;
        let ex = vec![exchange(1, "https://x.test/posts", &[], posts)];
        let s = find_data_source(&ex, &[], &BTreeMap::new(), &["the post I want".into()]).unwrap();
        assert_eq!(
            (s.list.as_str(), s.fields.get("text").map(String::as_str)),
            ("timeline", Some("text"))
        );
    }

    #[test]
    fn an_examples_field_counts_even_where_other_matches_are_elsewhere() {
        // Ids from links match in every entry; the text looked for only in one: its field still counts.
        let posts = r#"{"entries":[{"id":"10","quoted":{"result":{"legacy":{"text":"the post I want"}}}},{"id":"11","legacy":{"text":"other"}},{"id":"12","legacy":{"text":"the post I want"}},{"id":"13","legacy":{"text":"more"}}]}"#;
        let ex = vec![exchange(1, "https://x.test/posts", &[], posts)];
        let shown: Vec<String> = ["10", "11", "12", "13"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let s =
            find_data_source(&ex, &shown, &BTreeMap::new(), &["the post I want".into()]).unwrap();
        assert_eq!(s.list, "entries");
        assert_eq!(
            s.fields.get("text").map(String::as_str),
            Some("legacy.text"),
            "{:?}",
            s.fields
        );
    }

    #[test]
    fn none_when_no_response_holds_the_page() {
        let exchanges = vec![exchange(
            1,
            "https://g.test/api/x",
            &[],
            r#"{"a":["unrelated one","unrelated two"]}"#,
        )];
        let shown = vec![
            "repository one".into(),
            "repository two".into(),
            "repository three".into(),
        ];
        assert_eq!(
            find_data_source(&exchanges, &shown, &BTreeMap::new(), &[]),
            None
        );
    }

    #[test]
    fn inputs_in_a_request_body_become_parameters() {
        let mut e = exchange(
            1,
            "https://s.test/1/query",
            &[],
            r#"{"hits":[{"title":"rust one"},{"title":"rust two"},{"title":"rust three"}]}"#,
        );
        e.summary.method = "POST".into();
        e.request_body = Some(Body {
            size: 20,
            text: Some(r#"{"params":"query=rust&page=0"}"#.into()),
            base64: None,
            truncated: false,
        });
        let shown = vec!["rust one".into(), "rust two".into(), "rust three".into()];
        let inputs = BTreeMap::from([("q".to_string(), "rust".to_string())]);
        let s = find_data_source(&[e], &shown, &inputs, &[]).unwrap();
        assert_eq!(s.body.as_deref(), Some(r#"{"params":"query={q}&page=0"}"#));
        assert_eq!(s.list, "hits");
        assert_eq!(s.fields.get("title").map(String::as_str), Some("title"));
    }
}

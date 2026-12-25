//! A language pack's format, read the same way by the build (`build.rs`, where anything wrong stops it) and at run time
//! for the packs a user adds (`own`), where what is wrong is left out.

use std::collections::BTreeMap;

/// The texts by their keys, and what is wrong with the file, by line.
pub fn parse(text: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut map = BTreeMap::new();
    let mut wrong = Vec::new();
    for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let (n, line) = (n + 1, line.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            wrong.push(format!("line {n}: expected `key = value`"));
            continue;
        };
        let key = key.trim();
        let of_a_key =
            |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_';
        if key.is_empty() || !key.chars().all(of_a_key) {
            wrong.push(format!("line {n}: not a key before the `=`"));
            continue;
        }
        if map.contains_key(key) {
            wrong.push(format!("line {n}: `{key}` is there already"));
            continue;
        }
        map.insert(key.to_string(), value.trim().replace("\\n", "\n"));
    }
    (map, wrong)
}

/// `{name}` placeholders of a value, sorted.
pub fn placeholders(value: &str) -> Vec<&str> {
    let mut out: Vec<&str> = value
        .split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

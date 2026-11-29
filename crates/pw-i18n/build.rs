//! Build-time language pack selection: `locales/<PUROWSER_LOCALE>.lang` → Rust constants.
//! `en.lang` is the reference pack. A key missing from the selected pack falls back to English with a build
//! warning; a key that is not in the reference pack, or a missing pack, fails the build.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn parse(path: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut map = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("{}:{}: expected `key = value`", path.display(), n + 1));
        let key = k.trim();
        assert!(
            !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_'),
            "{}:{}: invalid key `{key}`",
            path.display(),
            n + 1
        );
        let value = v.trim().replace("\\n", "\n");
        assert!(
            map.insert(key.to_string(), value).is_none(),
            "{}:{}: duplicate key `{key}`",
            path.display(),
            n + 1
        );
    }
    map
}

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../locales");
    let locale = std::env::var("PUROWSER_LOCALE").unwrap_or_else(|_| "en".into());
    println!("cargo:rerun-if-env-changed=PUROWSER_LOCALE");
    println!("cargo:rerun-if-changed={}", dir.display());

    let reference = parse(&dir.join("en.lang"));
    let selected_path = dir.join(format!("{locale}.lang"));
    println!("cargo:rerun-if-changed={}", selected_path.display());
    let selected = if locale == "en" {
        reference.clone()
    } else {
        assert!(
            selected_path.exists(),
            "language pack not found: {}",
            selected_path.display()
        );
        parse(&selected_path)
    };
    for k in selected.keys() {
        assert!(
            reference.contains_key(k),
            "{locale}.lang: key `{k}` is not in the reference pack (en.lang)"
        );
    }

    let mut out =
        format!("/// Compiled language: `{locale}`.\npub const LOCALE: &str = {locale:?};\n");
    for (key, en) in &reference {
        let value = match selected.get(key) {
            Some(v) => v,
            None => {
                println!("cargo:warning={locale}.lang: `{key}` is missing, using English");
                en
            }
        };
        let ident = key.replace('.', "_").to_uppercase();
        out.push_str(&format!(
            "/// `{key}`\npub const {ident}: &str = {value:?};\n"
        ));
    }
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("strings.rs");
    std::fs::write(dest, out).unwrap();
}

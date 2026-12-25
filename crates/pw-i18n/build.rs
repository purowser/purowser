//! Every language pack in `locales/` (`<code>.lang`) compiled in, one picked at run time (`set_language`).
//! `en.lang` is the reference pack and comes first. A key missing from another pack falls back to English with a
//! build warning; a key that is not in the reference pack fails the build. Each key becomes a function
//! (`menu.file` → `MENU_FILE()`) that answers in the language in force.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "src/pack.rs"]
mod pack;

use pack::placeholders;

fn parse(path: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (map, wrong) = pack::parse(&text);
    assert!(wrong.is_empty(), "{}: {}", path.display(), wrong.join("; "));
    map
}

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed=src/pack.rs");

    let reference = parse(&dir.join("en.lang"));
    let mut codes: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_suffix(".lang").map(str::to_string)
        })
        .filter(|code| code != "en")
        .collect();
    codes.sort();
    codes.insert(0, "en".to_string());

    let mut packs = Vec::new();
    for code in &codes {
        let path = dir.join(format!("{code}.lang"));
        println!("cargo:rerun-if-changed={}", path.display());
        let pack = if code == "en" {
            reference.clone()
        } else {
            parse(&path)
        };
        for (k, v) in &pack {
            let en = reference.get(k).unwrap_or_else(|| {
                panic!("{code}.lang: key `{k}` is not in the reference pack (en.lang)")
            });
            // A translation that drops or adds a placeholder would show `{name}` to the user, or lose a value.
            assert_eq!(
                placeholders(v),
                placeholders(en),
                "{code}.lang: `{k}` has other placeholders than in English"
            );
        }
        assert_eq!(
            pack.get("language.code"),
            Some(code),
            "{code}.lang: `language.code` is its file's name"
        );
        packs.push(pack);
    }

    let keys: Vec<&String> = reference.keys().collect();
    let mut out = String::new();
    out.push_str("/// The languages compiled in, English first: their codes and names (each in its own language).\n");
    out.push_str(&format!(
        "pub const LANGUAGES: [(&str, &str); {}] = [\n",
        codes.len()
    ));
    for (code, pack) in codes.iter().zip(&packs) {
        let name = pack
            .get("language.name")
            .or_else(|| reference.get("language.name"))
            .cloned()
            .unwrap_or_else(|| code.clone());
        out.push_str(&format!("    ({code:?}, {name:?}),\n"));
    }
    out.push_str("];\n\n");
    out.push_str(&format!(
        "/// Every key, in the order of a pack's texts.\nstatic KEYS: [&str; {}] = {keys:?};\n\n",
        keys.len()
    ));
    out.push_str(&format!(
        "static TEXT: [[&str; {}]; {}] = [\n",
        keys.len(),
        codes.len()
    ));
    for (code, pack) in codes.iter().zip(&packs) {
        out.push_str("    [\n");
        for key in &keys {
            let value = match pack.get(*key) {
                Some(v) => v,
                None => {
                    println!("cargo:warning={code}.lang: `{key}` is missing, using English");
                    &reference[*key]
                }
            };
            out.push_str(&format!("        {value:?},\n"));
        }
        out.push_str("    ],\n");
    }
    out.push_str("];\n\n");
    for (i, key) in keys.iter().enumerate() {
        let ident = key.replace('.', "_").to_uppercase();
        out.push_str(&format!(
            "/// `{key}`\n#[allow(non_snake_case)]\n#[inline]\npub fn {ident}() -> &'static str {{\n    text({i})\n}}\n"
        ));
    }
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("strings.rs");
    std::fs::write(dest, out).unwrap();
}

//! User-facing strings. Every pack in `locales/` is compiled in; one is in force at a time, picked when the app
//! starts (`set_language`): the user's choice in Settings, or the Mac's own language. Code never contains UI text;
//! it calls the function for a key, such as `pw_i18n::MENU_FILE()`.

use std::sync::atomic::{AtomicUsize, Ordering};

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

/// The pack in force: an index into `LANGUAGES` (English until one is picked).
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn current() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

/// Puts the pack for `code` in force (`"tr"`, or a language tag such as `"tr-TR"`: its first part counts). False,
/// and nothing changes, when no pack has that language.
pub fn set_language(code: &str) -> bool {
    match index_of(code) {
        Some(i) => {
            CURRENT.store(i, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// The code of the pack in force.
pub fn language() -> &'static str {
    LANGUAGES[current()].0
}

/// The first of `preferred` (language tags, most wanted first, as the Mac lists them) that a pack speaks, else
/// English.
pub fn pick(preferred: &[String]) -> &'static str {
    preferred
        .iter()
        .find_map(|tag| index_of(tag))
        .map_or("en", |i| LANGUAGES[i].0)
}

fn index_of(code: &str) -> Option<usize> {
    let lang = code
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    LANGUAGES.iter().position(|(c, _)| *c == lang)
}

/// Fills `{name}` placeholders.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut s = template.to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test for all that touches the language in force: tests run side by side.
    #[test]
    fn packs_are_picked_at_run_time_and_fill_placeholders() {
        assert_eq!(LANGUAGES[0].0, "en");
        assert_eq!(language(), "en");
        assert_eq!(MENU_FILE(), "File");
        assert!(fill(ERROR_PROFILE_LOCKED_MESSAGE(), &[("path", "/x")]).ends_with("/x"));
        assert!(!set_language("xx"));
        assert_eq!(language(), "en", "an unknown language changes nothing");
        assert_eq!(pick(&["de-DE".into(), "tr-TR".into()]), "tr");
        assert_eq!(pick(&["de-DE".into()]), "en");
        assert_eq!(
            pick(&["es-MX".into(), "en-US".into()]),
            "es",
            "one Spanish for all"
        );
        assert!(set_language("tr-TR"));
        assert_eq!(language(), "tr");
        assert_eq!(MENU_FILE(), "Dosya");
        assert!(fill(ERROR_PROFILE_LOCKED_MESSAGE(), &[("path", "/x")]).ends_with("/x"));
        assert!(set_language("en"));
        assert_eq!(MENU_FILE(), "File");
    }
}

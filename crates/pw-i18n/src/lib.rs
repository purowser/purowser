//! User-facing strings. Every pack in `locales/` is compiled in, and the user may add packs of their own (`own`); one
//! is in force at a time, picked when the app starts (`set_language`): the user's choice in Settings, or the Mac's own
//! language. Code never contains UI text; it calls the function for a key, such as `pw_i18n::MENU_FILE()`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod own;
mod pack;

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

/// The English pack as it is written: what a translation is made from.
pub const REFERENCE: &str = include_str!("../../../locales/en.lang");

/// The user's own packs, put there once as the app starts.
static OWN: OnceLock<Vec<own::Pack>> = OnceLock::new();

/// The pack in force: an index into `LANGUAGES`, or past them into `OWN` (English until one is picked).
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn current() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

fn own_packs() -> &'static [own::Pack] {
    OWN.get().map_or(&[], Vec::as_slice)
}

/// The text of the `i`-th key in the language in force; in English where a pack of the user's own has none.
fn text(i: usize) -> &'static str {
    let at = current();
    match TEXT.get(at) {
        Some(pack) => pack[i],
        None => own_packs()
            .get(at - TEXT.len())
            .and_then(|pack| pack.text[i].as_deref())
            .unwrap_or(TEXT[0][i]),
    }
}

/// The user's own packs join the built-in ones: once, before a language is picked. False when some did already.
pub fn add_own(packs: Vec<own::Pack>) -> bool {
    OWN.set(packs).is_ok()
}

/// Every language there is, the built-in ones first: what each is chosen by (a built-in one's code, the name of the
/// user's own file) and its name in its own language.
pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    let own = own_packs().iter().map(|p| (&*p.code, &*p.name));
    LANGUAGES.iter().copied().chain(own)
}

/// How many texts of the language in force are in English, because the user's own pack has none for them.
pub fn missing() -> usize {
    let own = current().checked_sub(LANGUAGES.len());
    own.and_then(|i| own_packs().get(i))
        .map_or(0, own::Pack::missing)
}

/// The pack for `code`: the one chosen by just that (`"tr"`, `"brazilian_portuguese"`), else the built-in one for its
/// language (`"tr-TR"`: its first part counts).
fn find(code: &str) -> Option<usize> {
    let named = languages().position(|(c, _)| c.eq_ignore_ascii_case(code));
    named.or_else(|| built_in(code))
}

/// What `set_language(code)` would put in force: what it is chosen by, and its name.
pub fn found(code: &str) -> Option<(&'static str, &'static str)> {
    languages().nth(find(code)?)
}

/// The text of `key` in the pack that `set_language(code)` would put in force, whatever is in force now. None when
/// there is no such pack, or it is one of the user's own without that text.
pub fn said_in(code: &str, key: &str) -> Option<&'static str> {
    let key = KEYS.binary_search(&key).ok()?;
    let at = find(code)?;
    match TEXT.get(at) {
        Some(pack) => Some(pack[key]),
        None => own_packs().get(at - TEXT.len())?.text[key].as_deref(),
    }
}

/// Puts the pack for `code` in force. False, and nothing changes, when no pack has that language.
pub fn set_language(code: &str) -> bool {
    match find(code) {
        Some(i) => {
            CURRENT.store(i, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// What the pack in force is chosen by. (What a page is told is `LANGUAGE_CODE()`: a language tag in every pack.)
pub fn language() -> &'static str {
    languages().nth(current()).map_or("en", |(code, _)| code)
}

/// The first of `preferred` (language tags, most wanted first, as the Mac lists them) that a built-in pack speaks,
/// else English. (A pack of the user's own is in force only when they choose it.)
pub fn pick(preferred: &[String]) -> &'static str {
    preferred
        .iter()
        .find_map(|tag| built_in(tag))
        .map_or("en", |i| LANGUAGES[i].0)
}

fn built_in(code: &str) -> Option<usize> {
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

        // Packs of the user's own.
        let own = |code: &str, text: &str| own::read(code.into(), text, &[]).unwrap().0;
        assert!(add_own(vec![
            own(
                "mexican",
                "language.name = Mexicano\nmenu.file = Expediente"
            ),
            own(
                "brazilian_portuguese",
                "language.name = Português\nlanguage.code = pt-BR\nmenu.file = Arquivo"
            ),
        ]));
        assert!(!add_own(Vec::new()), "once");
        assert_eq!(missing(), 0);
        let codes: Vec<&str> = languages().map(|(code, _)| code).collect();
        assert_eq!(codes, ["en", "es", "tr", "mexican", "brazilian_portuguese"]);
        assert!(set_language("brazilian_portuguese"));
        assert_eq!((MENU_FILE(), LANGUAGE_CODE()), ("Arquivo", "pt-BR"));
        assert_eq!(language(), "brazilian_portuguese");
        assert_eq!(MENU_HELP(), "Help", "in English where the pack has nothing");
        assert_eq!(missing(), KEYS.len() - 3);
        assert_eq!(said_in("tr-TR", "menu.file"), Some("Dosya"));
        assert_eq!(said_in("mexican", "menu.file"), Some("Expediente"));
        assert_eq!(said_in("mexican", "menu.help"), None, "it has none");
        assert_eq!(said_in("en", "menu.none"), None);
        assert_eq!(said_in("xx", "menu.file"), None);
        assert!(!set_language("pt-BR"), "by its file's name only");
        assert_eq!(pick(&["pt-BR".into()]), "en", "only when it is chosen");
        assert!(set_language("mexican"));
        assert_eq!((MENU_FILE(), LANGUAGE_CODE()), ("Expediente", "en"));
        assert_eq!(found("es-AR"), Some(("es", "Español")));
        assert!(set_language("es-AR"));
        assert_eq!((language(), MENU_FILE()), ("es", "Archivo"));
        assert!(set_language("en"));
    }
}

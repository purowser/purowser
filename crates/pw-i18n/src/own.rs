//! Language packs of the user's own: `<language>.lang` files in a folder of theirs, beside the packs compiled in. Such a file
//! was written for some version of Purowser, by someone or something: whatever in it can't be used is left out, and
//! that text is in English. A built-in language can't be replaced.

use std::path::Path;

use crate::pack::{parse, placeholders};
use crate::{KEYS, LANGUAGES, TEXT};

/// No pack is this large (the English one has 60 KB), nor does anyone have so many.
const MOST_BYTES: u64 = 1024 * 1024;
const MOST_PACKS: usize = 100;
/// A longer name isn't a language's.
pub const LONGEST_NAME: usize = 40;
/// The text that is a language tag.
const CODE: &str = "language.code";

#[derive(Debug)]
pub struct Pack {
    /// What it is chosen by, its file's name: `japanese`, `brazilian_portuguese`. (A built-in one is by its code.)
    pub code: String,
    /// What the list calls it.
    pub name: String,
    /// In the order of `KEYS`; `None`: that text is in English.
    pub(crate) text: Vec<Option<String>>,
}

impl Pack {
    /// How many texts are in English because the file has none it could use.
    pub fn missing(&self) -> usize {
        self.text.iter().filter(|t| t.is_none()).count()
    }
}

/// What a folder holds.
#[derive(Debug, Default)]
pub struct Found {
    pub packs: Vec<Pack>,
    /// The files that aren't used at all.
    pub refused: Vec<String>,
    /// What to write in the log: why a file isn't used, and what of the others was left out.
    pub notes: Vec<String>,
}

/// A language tag as such are written, from one in any case, also with `_`: a language of two or three letters, then,
/// if it has them, a script of four and a region of two letters or three digits. (Nothing else is let in: the pages
/// give it to `Intl`, which throws at a tag that isn't one.)
fn tag(code: &str) -> Option<String> {
    let letters = |s: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic())
    };
    let mut parts = code.split(['-', '_']).peekable();
    let mut out = parts
        .next()
        .filter(|s| letters(s, 2..=3))?
        .to_ascii_lowercase();
    if let Some(script) = parts.next_if(|s| letters(s, 4..=4)) {
        let script = script.to_ascii_lowercase();
        out = format!("{out}-{}{}", script[..1].to_ascii_uppercase(), &script[1..]);
    }
    let region =
        |s: &&str| letters(s, 2..=2) || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()));
    if let Some(region) = parts.next_if(region) {
        out = format!("{out}-{}", region.to_ascii_uppercase());
    }
    parts.next().is_none().then_some(out)
}

/// What a language is chosen by, from its file's name without `.lang`: plain letters, words joined by `_`. (`system` is
/// the Mac's language in the settings.)
fn chosen_by(file: &str) -> Option<String> {
    let word = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphabetic());
    let name = file.to_ascii_lowercase();
    (name.split('_').all(word) && name != "system").then_some(name)
}

/// The packs in `dir`, by their files' names. A folder that isn't there has none.
pub fn load(dir: &Path) -> Found {
    let mut found = Found::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    let mut files: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && name.to_ascii_lowercase().ends_with(".lang"))
        .collect();
    files.sort();
    files.truncate(MOST_PACKS);
    for file in files {
        let code = chosen_by(&file[..file.len() - ".lang".len()]);
        let taken = |code: &String| {
            LANGUAGES.iter().any(|(c, _)| c == code) || found.packs.iter().any(|p| p.code == *code)
        };
        let read = match code {
            None => Err("its name has more than plain letters and `_`".to_string()),
            Some(code) if taken(&code) => Err(format!("there is a pack for {code} already")),
            Some(code) => {
                text_of(&dir.join(&file)).and_then(|text| read(code, &text, &found.packs))
            }
        };
        match read {
            Ok((pack, wrong)) => {
                if !wrong.is_empty() {
                    let first = wrong.iter().take(5).cloned().collect::<Vec<_>>().join("; ");
                    let n = wrong.len();
                    found
                        .notes
                        .push(format!("language file {file}: {n} left out: {first}"));
                }
                found.packs.push(pack);
            }
            Err(why) => {
                found
                    .notes
                    .push(format!("language file {file} isn't used: {why}"));
                found.refused.push(file);
            }
        }
    }
    found
}

fn text_of(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MOST_BYTES {
        return Err("not a file of a pack's size".into());
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// A pack from a file's text, and what of it was left out. No pack at all when no text of it can be used.
pub(crate) fn read(
    code: String,
    text: &str,
    others: &[Pack],
) -> Result<(Pack, Vec<String>), String> {
    let (mut texts, mut wrong) = parse(text);
    let own = texts.get("language.name").map(|n| n.trim().to_string());
    let text: Vec<Option<String>> = KEYS
        .iter()
        .zip(TEXT[0])
        .map(|(key, en)| {
            let value = texts.remove(*key)?;
            if value.is_empty() && !en.is_empty() {
                return None;
            }
            // Other placeholders would show `{name}` to the user, or lose a value.
            if placeholders(&value) != placeholders(en) {
                wrong.push(format!("`{key}` has other placeholders than in English"));
                return None;
            }
            if *key == CODE {
                let tag = tag(&value);
                if tag.is_none() {
                    wrong.push(format!("`{key}` isn't a language code"));
                }
                return tag;
            }
            Some(value)
        })
        .collect();
    // (A text that Purowser had once, or doesn't have yet.)
    wrong.extend(
        texts
            .keys()
            .map(|key| format!("`{key}` isn't a text of Purowser's")),
    );
    if text.iter().all(Option::is_none) {
        return Err("it has no text that can be used".into());
    }
    // Two of one name can't be told apart in the list.
    let same = |name: &str, other: &str| name.to_lowercase() == other.to_lowercase();
    let name = match own.filter(|n| {
        !n.is_empty() && n.chars().count() <= LONGEST_NAME && !n.contains(char::is_control)
    }) {
        None => code.clone(),
        Some(name)
            if LANGUAGES.iter().any(|(_, other)| same(&name, other))
                || others.iter().any(|p| same(&name, &p.name)) =>
        {
            format!("{name} ({code})")
        }
        Some(name) => name,
    };
    Ok((Pack { code, name, text }, wrong))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> (Pack, Vec<String>) {
        read("xx".into(), text, &[]).unwrap()
    }
    fn of<'a>(pack: &'a Pack, key: &str) -> Option<&'a str> {
        pack.text[KEYS.iter().position(|k| *k == key).unwrap()].as_deref()
    }

    #[test]
    fn a_pack_is_read_at_run_time_as_the_build_reads_it() {
        for (i, (code, name)) in LANGUAGES.iter().enumerate() {
            let file = format!("{}/../../locales/{code}.lang", env!("CARGO_MANIFEST_DIR"));
            let (pack, wrong) = texts(&std::fs::read_to_string(file).unwrap());
            assert_eq!(wrong, Vec::<String>::new());
            assert_eq!(pack.missing(), 0, "{name}");
            for (n, text) in pack.text.iter().enumerate() {
                assert_eq!(text.as_deref(), Some(TEXT[i][n]), "{code}: {}", KEYS[n]);
            }
        }
    }

    #[test]
    fn what_cannot_be_used_is_left_out() {
        let (pack, wrong) = texts(
            "\u{feff}# a note\r\nmenu.file = Datei\r\nno equals sign\nMenu.Edit = X\nmenu.file = Twice\nmenu.view =\n\
             settings.journal_n_days = {m} Tage\nsettings.language.system = System\nnot.a.key = x\nmenu.help = a\\nb = c\n\
             language.code = German",
        );
        assert_eq!(of(&pack, "menu.file"), Some("Datei"), "the first one holds");
        assert_eq!(of(&pack, "menu.help"), Some("a\nb = c"));
        for key in [
            "menu.edit",
            "menu.view",
            "settings.journal_n_days",
            "settings.language.system",
            "language.code",
        ] {
            assert_eq!(of(&pack, key), None, "{key}");
        }
        assert_eq!(pack.missing(), KEYS.len() - 2);
        assert_eq!(wrong.len(), 7, "{wrong:?}");
        assert!(read("xx".into(), "nothing\nhere = to use", &[]).is_err());
    }

    #[test]
    fn a_name_in_the_list_is_nobody_elses() {
        let name = |text: &str, others: &[Pack]| {
            let text = format!("menu.file = x\n{text}");
            read("brazilian".into(), &text, others).unwrap().0.name
        };
        assert_eq!(name("language.name = Português", &[]), "Português");
        assert_eq!(name("", &[]), "brazilian");
        assert_eq!(name("language.name = ENGLISH", &[]), "ENGLISH (brazilian)");
        assert_eq!(
            name(&format!("language.name = {}", "x".repeat(41)), &[]),
            "brazilian"
        );
        assert_eq!(name("language.name = a\\nb", &[]), "brazilian");
        let other = read("european".into(), "language.name = Português", &[])
            .unwrap()
            .0;
        assert_eq!(
            name("language.name = Português", &[other]),
            "Português (brazilian)"
        );
    }

    #[test]
    fn a_file_is_named_in_plain_letters() {
        for (from, to) in [
            ("japanese", "japanese"),
            ("Brazilian_Portuguese", "brazilian_portuguese"),
        ] {
            assert_eq!(chosen_by(from).as_deref(), Some(to), "{from}");
        }
        for no in [
            "",
            "_",
            "a_",
            "a__b",
            "pt-BR",
            "german2",
            "a b",
            "português",
            "../ja",
            "+",
            "System",
        ] {
            assert_eq!(chosen_by(no), None, "{no}");
        }
    }

    #[test]
    fn a_language_code_is_one_the_pages_can_use() {
        let code = |code: &str| {
            let (pack, _) = texts(&format!("menu.file = x\nlanguage.code = {code}"));
            of(&pack, CODE).map(str::to_string)
        };
        assert_eq!(code("pt_br").as_deref(), Some("pt-BR"));
        assert_eq!(code("Portuguese"), None);
        for (from, to) in [
            ("ja", "ja"),
            ("PT_br", "pt-BR"),
            ("zh-hant", "zh-Hant"),
            ("zh-HANT-tw", "zh-Hant-TW"),
            ("es-419", "es-419"),
            ("fil", "fil"),
        ] {
            assert_eq!(tag(from).as_deref(), Some(to), "{from}");
        }
        for no in [
            "", "j", "japanese", "ja-", "-ja", "ja-1", "ja-JP-x", "pt-BR-BR", "日本", "../ja",
            "ja JP",
        ] {
            assert_eq!(tag(no), None, "{no}");
        }
    }

    #[test]
    fn a_folder_adds_languages_and_replaces_none() {
        let dir = std::env::temp_dir().join(format!("pw-i18n-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("reference")).unwrap();
        for (file, text) in [
            (
                "Brazilian_Portuguese.lang",
                "language.name = Português\nmenu.file = Arquivo",
            ),
            ("pt-BR.lang", "menu.file = Ficheiro"),
            ("EN.lang", "menu.file = Mine"),
            ("tr.lang", "menu.file = Mine"),
            ("mexican.lang", "menu.file = Archivo"),
            ("português.lang", "menu.file = Arquivo"),
            ("system.lang", "menu.file = Mine"),
            ("ja.lang", "nothing to use"),
            (".fr.lang", "menu.file = Fichier"),
            ("fr.txt", "menu.file = Fichier"),
            ("reference/de.lang", "menu.file = Datei"),
        ] {
            std::fs::write(dir.join(file), text).unwrap();
        }
        std::fs::write(dir.join("ko.lang"), b"menu.file = \xff").unwrap();
        std::fs::create_dir_all(dir.join("it.lang")).unwrap();
        let big = std::fs::File::create(dir.join("nl.lang")).unwrap();
        big.set_len(MOST_BYTES + 1).unwrap();
        let found = load(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let codes: Vec<&str> = found.packs.iter().map(|p| p.code.as_str()).collect();
        assert_eq!(codes, ["brazilian_portuguese", "mexican"]);
        assert_eq!(
            found.refused,
            [
                "EN.lang",
                "it.lang",
                "ja.lang",
                "ko.lang",
                "nl.lang",
                "português.lang",
                "pt-BR.lang",
                "system.lang",
                "tr.lang"
            ]
        );
        assert_eq!(found.notes.len(), found.refused.len(), "{:?}", found.notes);
        assert!(load(&dir).packs.is_empty(), "a folder that isn't there");
    }
}

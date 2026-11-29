//! User-facing strings. Values come from the `locales/<PUROWSER_LOCALE>.lang` pack at build time (default `en`).
//! Code never contains UI text; it uses constants such as `pw_i18n::MENU_FILE`.

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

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

    #[test]
    fn english_values_and_placeholders_fill() {
        if LOCALE == "en" {
            assert_eq!(MENU_FILE, "File");
        }
        assert!(fill(ERROR_PROFILE_LOCKED_MESSAGE, &[("path", "/x")]).ends_with("/x"));
    }
}

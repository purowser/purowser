//! JSON that JavaScript wrote.
//!
//! A string of JavaScript is made of 16-bit units, and most emoji take two of them. `text.slice(0, 120)` can end between
//! the two, and leaves half of a character. JavaScript writes such a half to JSON as an escape (`"\ud83d"`), which
//! no reader that wants whole characters takes: one of them loses the whole answer it stands in.

use std::borrow::Cow;

use serde::de::DeserializeOwned;

/// What JavaScript wrote as JSON, half of a character read as `U+FFFD` (�).
pub fn from_js<T: DeserializeOwned>(json: &str) -> serde_json::Result<T> {
    serde_json::from_str(&whole(json))
}

/// The same from a request's body (`None`: no such JSON).
pub fn from_js_bytes<T: DeserializeOwned>(json: &[u8]) -> Option<T> {
    from_js(std::str::from_utf8(json).ok()?).ok()
}

/// The same JSON, with `\ufffd` for every escaped half that stands alone. Both halves side by side are a character.
pub fn whole(json: &str) -> Cow<'_, str> {
    // Nearly always there is none, in megabytes of text at times.
    if !json.contains("\\ud") && !json.contains("\\uD") {
        return Cow::Borrowed(json);
    }
    let unit = |at: usize| -> Option<u16> {
        let digits = json.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let bytes = json.as_bytes();
    let mut out = String::with_capacity(json.len());
    let (mut kept, mut i) = (0, 0);
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            i += 1;
            continue;
        }
        match unit(i) {
            Some(0xD800..=0xDBFF) if matches!(unit(i + 6), Some(0xDC00..=0xDFFF)) => i += 12,
            Some(0xD800..=0xDFFF) => {
                out.push_str(&json[kept..i]);
                out.push_str("\\ufffd");
                i += 6;
                kept = i;
            }
            Some(_) => i += 6,
            // `\\`, `\"`, `\n`: the character after the backslash is part of it.
            None => i += 2,
        }
    }
    out.push_str(&json[kept..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn read(json: &str) -> Value {
        from_js(json).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    #[test]
    fn half_of_a_character_is_read() {
        // What `JSON.stringify('Half ' + '😀'[0])` gives; the crate alone refuses it.
        assert!(serde_json::from_str::<Value>(r#""Half \ud83d""#).is_err());
        assert_eq!(read(r#""Half \ud83d""#), json!("Half \u{fffd}"));
        assert_eq!(read(r#""\ude00 half""#), json!("\u{fffd} half"));
        assert_eq!(
            read(r#""\ud83d\ud83d\ude00""#),
            json!("\u{fffd}\u{1F600}"),
            "the first alone, the others a character"
        );
        assert_eq!(read(r#""\uDE00\uD83D""#), json!("\u{fffd}\u{fffd}"));
        assert_eq!(
            read(r#"{"Half \ud83d": ["\ud83d", 1], "n": "\ud83dx"}"#),
            json!({"Half \u{fffd}": ["\u{fffd}", 1], "n": "\u{fffd}x"})
        );
        let body = br#"{"n": "\ud83dx"}"#;
        assert_eq!(from_js_bytes(body), Some(json!({"n": "\u{fffd}x"})));
        assert_eq!(from_js_bytes::<Value>(b"\"\xff\""), None);
    }

    #[test]
    fn whole_characters_and_other_escapes_stay() {
        for text in [
            r#""\ud83d\ude00 and 😀""#,
            r#""\\ud83d is how it is written""#,
            r#""C:\\\\ud83d\\""#,
            r#""é ü ş \u00e9 \n \" \\ \/ \ud7ff \ue000""#,
            r#"{"a": [1, 2.5, null, true], "b": "ud83d"}"#,
        ] {
            assert_eq!(read(text), serde_json::from_str::<Value>(text).unwrap());
        }
        assert_eq!(read(r#""\\ud83d""#), json!("\\ud83d"), "words, no escape");
        assert_eq!(
            read(r#""\\\ud83d""#),
            json!("\\\u{fffd}"),
            "a backslash, then a half"
        );
    }

    #[test]
    fn broken_json_is_still_refused() {
        for text in [r#""\ud83""#, r#""\ud83d"#, r#"{"a": \ud83d}"#, "\\ud", ""] {
            assert!(from_js::<Value>(text).is_err(), "{text}");
        }
    }
}

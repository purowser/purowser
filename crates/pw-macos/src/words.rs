//! A page's strings on their way out of WebKit.
//!
//! A page can hold half of a character: its own script cut a title in the middle of an emoji (`pw_protocol::js`). For
//! the system that is a string like any other, but it has no UTF-8: asked for it, the system gives no text at all, and
//! `NSString::to_string` takes that for a text without a pointer. So whatever a page wrote is read here.

use std::ptr::NonNull;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSRange, NSString, NSUTF8StringEncoding};

/// The string as ours, half of a character as `U+FFFD` (�).
pub fn of(s: &NSString) -> String {
    let units = s.length();
    if units == 0 {
        return String::new();
    }
    // The pool frees the system's copy of a long text right away.
    let whole = autoreleasepool(|_| {
        let utf8 = NonNull::new(s.UTF8String().cast_mut())?;
        let len = s.lengthOfBytesUsingEncoding(NSUTF8StringEncoding);
        // SAFETY: the string's own UTF-8, so many bytes of it, there until the pool ends.
        let bytes = unsafe { std::slice::from_raw_parts(utf8.as_ptr().cast::<u8>(), len) };
        Some(String::from_utf8_lossy(bytes).into_owned())
    });
    if let Some(text) = whole.filter(|t| !t.is_empty()) {
        return text;
    }
    let mut text = vec![0u16; units];
    if let Some(into) = NonNull::new(text.as_mut_ptr()) {
        // SAFETY: room for as many units as the string has.
        unsafe { s.getCharacters_range(into, NSRange::new(0, units)) };
    }
    String::from_utf16_lossy(&text)
}

/// What a script gave back, or a message it sent, as text: a string as it is, a number as it is written.
pub fn described(value: &AnyObject) -> String {
    let text: Retained<NSString> = unsafe { objc2::msg_send![value, description] };
    of(&text)
}

/// The text in plain letters (`Köşe ısı` → `Kose isi`), for names in code and of files.
pub fn plain_letters(text: &str) -> String {
    if text.is_ascii() {
        return text.into();
    }
    let how = NSString::from_str("Any-Latin; Latin-ASCII");
    let plain = NSString::from_str(text).stringByApplyingTransform_reverse(&how, false);
    plain.map_or_else(|| text.into(), |s| of(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(units: &[u16]) -> Retained<NSString> {
        let at = NonNull::new(units.as_ptr().cast_mut()).unwrap();
        unsafe { NSString::stringWithCharacters_length(at, units.len()) }
    }

    #[test]
    fn plain_letters_for_names() {
        assert_eq!(plain_letters("Köşe ısı ÇĞ"), "Kose isi CG");
        assert_eq!(plain_letters("Заказ"), "Zakaz");
        assert_eq!(plain_letters("Place order"), "Place order");
    }

    #[test]
    fn half_of_a_character_doesnt_lose_the_text() {
        let whole = "Tea ☕ and 😀, é";
        assert_eq!(of(&NSString::from_str(whole)), whole);
        assert_eq!(of(&NSString::from_str("")), "");
        assert_eq!(of(&string(&[0x48, 0x69, 0xD83D])), "Hi\u{fffd}");
        assert_eq!(of(&string(&[0xDE00, 0x48])), "\u{fffd}H");
        assert_eq!(
            of(&string(&[0xD83D, 0xDE00, 0xD83D, 0x21])),
            "\u{1F600}\u{fffd}!"
        );
        assert_eq!(described(&string(&[0x48, 0xD83D])), "H\u{fffd}");
        // A NUL in the middle is text like any other.
        assert_eq!(of(&string(&[0x61, 0, 0x62])), "a\0b");
    }
}

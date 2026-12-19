//! A document's bytes as text, in the encoding a browser would read them in (`pw_core::charset`): decoded by
//! Foundation, which knows the encodings pages use (windows-1254, Shift_JIS, GBK…). Safe off the main thread.

use std::ffi::c_void;

use objc2::AnyThread;
use objc2_foundation::{NSData, NSString};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringConvertIANACharSetNameToEncoding(name: *const c_void) -> u32;
    fn CFStringConvertEncodingToNSStringEncoding(encoding: u32) -> usize;
}

/// `kCFStringEncodingInvalidId`: a name Foundation doesn't know.
const UNKNOWN: u32 = 0xffff_ffff;

/// `bytes` as text. `declared`: the encoding the server named (its `Content-Type`'s `charset`); `html`: the
/// document's own `<meta>` counts too. Bytes the encoding can't read come out as UTF-8 would read them.
pub fn decode(bytes: &[u8], declared: Option<&str>, html: bool) -> String {
    let (name, skip) = pw_core::charset::detect(bytes, declared, html);
    let bytes = &bytes[skip..];
    if name == "utf-8" {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let label = NSString::from_str(&name);
    let encoding = unsafe {
        CFStringConvertIANACharSetNameToEncoding(&*label as *const NSString as *const c_void)
    };
    if encoding != UNKNOWN {
        let encoding = unsafe { CFStringConvertEncodingToNSStringEncoding(encoding) };
        let data = NSData::with_bytes(bytes);
        if let Some(text) = NSString::initWithData_encoding(NSString::alloc(), &data, encoding) {
            return text.to_string();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page in windows-1254 reads right whether the server or the page says so; a page that says nothing is read
    /// as UTF-8 when it is UTF-8.
    #[test]
    fn older_encodings_read_right() {
        let words = b"<p>\xC7i\xE7ek \xFD\xFE\xFD\xF0\xFD</p>";
        assert_eq!(
            decode(words, Some("windows-1254"), true),
            "<p>Çiçek ışığı</p>"
        );
        let mut meta = b"<meta charset=iso-8859-9>".to_vec();
        meta.extend_from_slice(words);
        assert!(decode(&meta, None, true).ends_with("<p>Çiçek ışığı</p>"));
        assert_eq!(
            decode("<p>Çiçek</p>".as_bytes(), None, true),
            "<p>Çiçek</p>"
        );
        assert_eq!(
            decode(b"\xEF\xBB\xBFhi", None, true),
            "hi",
            "the byte order mark isn't text"
        );
        assert_eq!(
            decode(&[0x82, 0xA0], Some("shift_jis"), false),
            "あ",
            "an encoding of another script"
        );
    }
}

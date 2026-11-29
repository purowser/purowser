//! What the user's keyboard layout types, for shortcuts that are a character on some layouts and a chord on others.
//!
//! Zoom In is ⌘+ everywhere, and that works where "+" (or "=", its key on a US keyboard) is typed without Shift. On
//! a layout where both need Shift it can't: on Turkish Q "+" is ⇧4, and ⌘⇧4 is the system's screenshot, which the
//! browser never sees. There the unshifted key beside "-" stands in ("*" on Turkish Q), and the menu shows it.

use std::ffi::c_void;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn UCKeyTranslate(
        layout: *const c_void,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard_type: u32,
        options: u32,
        dead_keys: *mut u32,
        max: usize,
        length: *mut usize,
        out: *mut u16,
    ) -> i32;
    fn LMGetKbdType() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(object: *const c_void);
}

/// `kUCKeyActionDown`, `kUCKeyTranslateNoDeadKeysMask`.
const KEY_DOWN: u16 = 0;
const NO_DEAD_KEYS: u32 = 1;
/// The two keys to the right of "0" on the number row: "-" and "=" on a US keyboard.
const BESIDE_ZERO: [u16; 2] = [0x1b, 0x18];
/// Key codes of the keys that type characters.
const TYPING_KEYS: std::ops::Range<u16> = 0..0x33;

/// What each key types without modifiers in the current layout, to ask more than once.
struct Layout {
    source: *const c_void,
    data: *const u8,
}

impl Layout {
    fn current() -> Option<Self> {
        let source = unsafe { TISCopyCurrentKeyboardLayoutInputSource() };
        if source.is_null() {
            return None;
        }
        let data = unsafe { TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) };
        if data.is_null() {
            unsafe { CFRelease(source) };
            return None;
        }
        Some(Self {
            source,
            data: unsafe { CFDataGetBytePtr(data) },
        })
    }

    fn typed(&self, key: u16) -> Option<char> {
        let (mut dead, mut length, mut out) = (0u32, 0usize, [0u16; 4]);
        let status = unsafe {
            UCKeyTranslate(
                self.data.cast(),
                key,
                KEY_DOWN,
                0,
                u32::from(LMGetKbdType()),
                NO_DEAD_KEYS,
                &mut dead,
                out.len(),
                &mut length,
                out.as_mut_ptr(),
            )
        };
        (status == 0 && length == 1)
            .then(|| char::from_u32(u32::from(out[0])))
            .flatten()
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        unsafe { CFRelease(self.source) };
    }
}

/// The key that stands in for "+" in Zoom In on the current layout; `None` where "+" or "=" is typed without Shift
/// (⌘+ and ⌘= work), or nothing fits.
pub fn zoom_in_stand_in() -> Option<char> {
    let layout = Layout::current()?;
    stand_in(|key| layout.typed(key))
}

/// On a layout that types neither "+" nor "=" without Shift: the unshifted key beside "-" on the number row, when it
/// is a sign and "-" is its neighbour (the pair a US keyboard zooms with).
fn stand_in(typed: impl Fn(u16) -> Option<char>) -> Option<char> {
    if TYPING_KEYS.filter_map(&typed).any(|c| c == '+' || c == '=') {
        return None;
    }
    let other = match BESIDE_ZERO.map(&typed) {
        [Some(c), Some('-')] | [Some('-'), Some(c)] => c,
        _ => return None,
    };
    (other.is_ascii_punctuation() && other != '-').then_some(other)
}

#[cfg(test)]
mod tests {
    use super::stand_in;

    fn layout(keys: &'static [(u16, char)]) -> impl Fn(u16) -> Option<char> {
        move |key| keys.iter().find(|(k, _)| *k == key).map(|(_, c)| *c)
    }

    #[test]
    fn zoom_in_has_a_key_on_every_layout() {
        // US: "-" and "=" beside 0. ⌘= works, nothing stands in.
        assert_eq!(
            stand_in(layout(&[(0x1b, '-'), (0x18, '='), (0x1d, '0')])),
            None
        );
        // German: "+" has a key of its own.
        assert_eq!(
            stand_in(layout(&[
                (0x1b, 'ß'),
                (0x18, '´'),
                (0x1e, '+'),
                (0x2c, '-')
            ])),
            None
        );
        // Turkish Q (PC): "+" is Shift+4, "=" is Shift+0; "*" and "-" are beside 0.
        assert_eq!(
            stand_in(layout(&[
                (0x15, '4'),
                (0x1d, '0'),
                (0x1b, '*'),
                (0x18, '-')
            ])),
            Some('*')
        );
        // The pair the other way round.
        assert_eq!(stand_in(layout(&[(0x1b, '-'), (0x18, '/')])), Some('/'));
        // No "-" beside it, or a letter there: nothing stands in.
        assert_eq!(stand_in(layout(&[(0x1b, '*'), (0x18, '/')])), None);
        assert_eq!(stand_in(layout(&[(0x1b, 'ğ'), (0x18, '-')])), None);
        assert_eq!(stand_in(layout(&[])), None);
    }
}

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

/// Shift and Option as `UCKeyTranslate` takes them (the Carbon modifier bits shifted right by 8).
const UC_SHIFT: u32 = 0x02;
const UC_OPTION: u32 = 0x08;
/// The ISO keyboard's extra key beside the left Shift (no such key on an ANSI keyboard).
const ISO_SECTION: u16 = 0x0a;
/// `KBGetLayoutType`'s answer for an ANSI keyboard (`'ANSI'`).
const KEYBOARD_ANSI: u32 = u32::from_be_bytes(*b"ANSI");

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn KBGetLayoutType(keyboard_type: i16) -> u32;
}

impl Layout {
    /// What `key` types with `modifiers` (`UC_SHIFT`, `UC_OPTION`), and whether it is a dead key (an accent that waits
    /// for the letter it goes on).
    fn typed_with(&self, key: u16, modifiers: u32) -> Option<(char, bool)> {
        let kind = u32::from(unsafe { LMGetKbdType() });
        let translate = |options: u32, dead: &mut u32| {
            let (mut length, mut out) = (0usize, [0u16; 4]);
            let status = unsafe {
                UCKeyTranslate(
                    self.data.cast(),
                    key,
                    KEY_DOWN,
                    modifiers,
                    kind,
                    options,
                    dead,
                    out.len(),
                    &mut length,
                    out.as_mut_ptr(),
                )
            };
            (status == 0 && length == 1)
                .then(|| char::from_u32(u32::from(out[0])))
                .flatten()
        };
        let mut state = 0u32;
        let first = translate(0, &mut state);
        let dead = first.is_none() && state != 0;
        let mut ignored = 0u32;
        translate(NO_DEAD_KEYS, &mut ignored).map(|c| (c, dead))
    }
}

/// How a person on this Mac types one character: its key, whether Shift and Option are held, and what the key
/// types alone (`charactersIgnoringModifiers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedKey {
    pub code: u16,
    pub shift: bool,
    pub option: bool,
    pub base: char,
}

/// Each character the current layout types with one key, alone or with Shift, Option or both.
pub type TypingMap = std::collections::HashMap<char, TypedKey>;

/// The current layout's `TypingMap`. Main thread only (the input source APIs are).
pub fn typing_map() -> Option<TypingMap> {
    let layout = Layout::current()?;
    let ansi = unsafe { KBGetLayoutType(i16::from(LMGetKbdType())) } == KEYBOARD_ANSI;
    Some(typing_map_from(
        |key, modifiers| layout.typed_with(key, modifiers),
        ansi,
    ))
}

/// What a person reaches for first: the key alone, then with Shift, then Option, then both; a dead key never (its
/// accent waits for a letter), nor a key the keyboard doesn't have, nor the number pad (its digits are on the
/// number row too).
fn typing_map_from(typed: impl Fn(u16, u32) -> Option<(char, bool)>, ansi: bool) -> TypingMap {
    let mut map = TypingMap::new();
    for (shift, option) in [(false, false), (true, false), (false, true), (true, true)] {
        let modifiers = if shift { UC_SHIFT } else { 0 } | if option { UC_OPTION } else { 0 };
        for code in TYPING_KEYS.filter(|k| !(ansi && *k == ISO_SECTION)) {
            let Some((c, false)) = typed(code, modifiers) else {
                continue;
            };
            if c.is_control() {
                continue;
            }
            let base = typed(code, 0).map_or(c, |(b, _)| b);
            map.entry(c).or_insert(TypedKey {
                code,
                shift,
                option,
                base,
            });
        }
    }
    map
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
    use super::{TypedKey, UC_OPTION, UC_SHIFT, stand_in, typing_map_from};

    /// A small Turkish Q (Mac): what a key types alone, with Shift, with Option; `´` on Option+E is a dead key.
    fn turkish_q(key: u16, modifiers: u32) -> Option<(char, bool)> {
        let row: &[(u16, char, char, char)] = &[
            (12, 'q', 'Q', '@'),
            (34, 'ı', 'I', 'î'),
            (39, 'i', 'İ', '¨'),
            (44, '.', ':', '÷'),
            (24, '-', '_', '|'),
            (19, '2', '\'', '™'),
            (14, 'e', 'E', '´'),
            (10, '<', '>', '≤'),
            (49, ' ', ' ', ' '),
            (36, '\r', '\r', '\r'),
        ];
        let (_, alone, shifted, option) = row.iter().find(|r| r.0 == key)?;
        Some(match modifiers {
            0 => (*alone, false),
            UC_SHIFT => (*shifted, false),
            UC_OPTION => (*option, key == 14),
            _ => return None,
        })
    }

    #[test]
    fn typed_characters_come_from_the_layouts_own_keys() {
        let map = typing_map_from(turkish_q, false);
        let key = |code, shift, option, base| TypedKey {
            code,
            shift,
            option,
            base,
        };
        assert_eq!(map[&'.'], key(44, false, false, '.'));
        assert_eq!(map[&'@'], key(12, false, true, 'q'));
        assert_eq!(map[&'i'], key(39, false, false, 'i'));
        assert_eq!(map[&'ı'], key(34, false, false, 'ı'));
        assert_eq!(map[&'İ'], key(39, true, false, 'i'));
        assert_eq!(map[&'I'], key(34, true, false, 'ı'));
        assert_eq!(map[&'-'], key(24, false, false, '-'));
        assert_eq!(map[&'\''], key(19, true, false, '2'));
        // Alone before Shift: the space bar types ' ' every way.
        assert_eq!(map[&' '], key(49, false, false, ' '));
        // A dead key isn't typed; Return isn't a character; nor is what no key types.
        assert!(!map.contains_key(&'´'));
        assert!(!map.contains_key(&'\r'));
        assert!(!map.contains_key(&'#'));
        // The ISO keyboard's extra key is left out on an ANSI keyboard.
        assert_eq!(map[&'<'].code, 10);
        assert!(!typing_map_from(turkish_q, true).contains_key(&'<'));
    }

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

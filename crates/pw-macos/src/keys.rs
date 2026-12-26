//! Trusted keyboard input for agent tabs: native key events sent straight to the web view,
//! one at a time, each confirmed processed before the next. Text a plain key event can't produce (non-ASCII,
//! emoji) goes through `insertText:`, which fires a trusted `input` event without `keydown`.

use objc2::msg_send;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSPoint, NSString};
use objc2_web_kit::WKWebView;

/// One key press: what `keyDown:` / `keyUp:` need.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub code: u16,
    pub chars: String,
    /// `charactersIgnoringModifiers`.
    pub base: String,
    pub flags: NSEventModifierFlags,
}

/// Either a key event or text for `insertText:`.
#[derive(Debug, Clone, PartialEq)]
pub enum Stroke {
    Key(Key),
    Insert(String),
}

// ANSI virtual key codes (Carbon `kVK_*`); unshifted character → code.
const ANSI: &[(char, u16)] = &[
    ('a', 0),
    ('s', 1),
    ('d', 2),
    ('f', 3),
    ('h', 4),
    ('g', 5),
    ('z', 6),
    ('x', 7),
    ('c', 8),
    ('v', 9),
    ('b', 11),
    ('q', 12),
    ('w', 13),
    ('e', 14),
    ('r', 15),
    ('y', 16),
    ('t', 17),
    ('1', 18),
    ('2', 19),
    ('3', 20),
    ('4', 21),
    ('6', 22),
    ('5', 23),
    ('=', 24),
    ('9', 25),
    ('7', 26),
    ('-', 27),
    ('8', 28),
    ('0', 29),
    (']', 30),
    ('o', 31),
    ('u', 32),
    ('[', 33),
    ('i', 34),
    ('p', 35),
    ('l', 37),
    ('j', 38),
    ('\'', 39),
    ('k', 40),
    (';', 41),
    ('\\', 42),
    (',', 43),
    ('/', 44),
    ('n', 45),
    ('m', 46),
    ('.', 47),
    ('`', 50),
    (' ', 49),
];
// US layout: shifted character → unshifted.
const SHIFTED: &[(char, char)] = &[
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
    ('~', '`'),
];

fn named(name: &str) -> Option<(u16, &'static str)> {
    Some(match name {
        "Enter" | "Return" => (36, "\r"),
        "Tab" => (48, "\t"),
        "Space" => (49, " "),
        "Backspace" => (51, "\u{7f}"),
        "Escape" => (53, "\u{1b}"),
        "Delete" => (117, "\u{f728}"),
        "ArrowUp" => (126, "\u{f700}"),
        "ArrowDown" => (125, "\u{f701}"),
        "ArrowLeft" => (123, "\u{f702}"),
        "ArrowRight" => (124, "\u{f703}"),
        "Home" => (115, "\u{f729}"),
        "End" => (119, "\u{f72b}"),
        "PageUp" => (116, "\u{f72c}"),
        "PageDown" => (121, "\u{f72d}"),
        "F1" => (122, "\u{f704}"),
        "F2" => (120, "\u{f705}"),
        "F3" => (99, "\u{f706}"),
        "F4" => (118, "\u{f707}"),
        "F5" => (96, "\u{f708}"),
        "F6" => (97, "\u{f709}"),
        "F7" => (98, "\u{f70a}"),
        "F8" => (100, "\u{f70b}"),
        "F9" => (101, "\u{f70c}"),
        "F10" => (109, "\u{f70d}"),
        "F11" => (103, "\u{f70e}"),
        "F12" => (111, "\u{f70f}"),
        _ => return None,
    })
}

fn char_key(c: char) -> Option<Key> {
    let lower = c.to_ascii_lowercase();
    let (base, shift) = if c.is_ascii_uppercase() {
        (lower, true)
    } else if let Some((_, b)) = SHIFTED.iter().find(|(s, _)| *s == c) {
        (*b, true)
    } else {
        (c, false)
    };
    let code = ANSI.iter().find(|(ch, _)| *ch == base)?.1;
    Some(Key {
        code,
        chars: c.to_string(),
        base: base.to_string(),
        flags: if shift {
            NSEventModifierFlags::Shift
        } else {
            NSEventModifierFlags::empty()
        },
    })
}

/// A character as a person on this Mac types it: the layout's own key, with Shift and Option as it needs them.
fn layout_key(c: char, layout: &crate::keyboard::TypingMap) -> Option<Key> {
    let k = layout.get(&c)?;
    let mut flags = NSEventModifierFlags::empty();
    if k.shift {
        flags |= NSEventModifierFlags::Shift;
    }
    if k.option {
        flags |= NSEventModifierFlags::Option;
    }
    Some(Key {
        code: k.code,
        chars: c.to_string(),
        base: k.base.to_string(),
        flags,
    })
}

/// Strokes for typing `text` through the keyboard layout this Mac has (`keyboard::typing_map`): each character goes
/// as the key that types it there, so a page that reads `code` sees the layout a person here types with. A character
/// the layout doesn't type with one key (or with no layout given) goes as US-layout ASCII, and anything else through
/// `insertText:` runs.
pub fn strokes_for_text_on(text: &str, layout: Option<&crate::keyboard::TypingMap>) -> Vec<Stroke> {
    let mut out = Vec::new();
    for c in text.chars() {
        let key = match c {
            '\n' => named("Enter").map(|(code, ch)| Key {
                code,
                chars: ch.into(),
                base: ch.into(),
                flags: NSEventModifierFlags::empty(),
            }),
            '\t' => named("Tab").map(|(code, ch)| Key {
                code,
                chars: ch.into(),
                base: ch.into(),
                flags: NSEventModifierFlags::empty(),
            }),
            c => layout
                .and_then(|l| layout_key(c, l))
                .or_else(|| char_key(c)),
        };
        match (key, out.last_mut()) {
            (Some(k), _) => out.push(Stroke::Key(k)),
            (None, Some(Stroke::Insert(s))) => s.push(c),
            (None, _) => out.push(Stroke::Insert(c.to_string())),
        }
    }
    out
}

/// Parses `Shift+Tab`, `Meta+a`, `Enter`, `x`.
pub fn parse_chord(chord: &str) -> Result<Key, String> {
    let mut parts: Vec<&str> = chord.split('+').collect();
    // `+` itself, or a chord ending in it (`Shift++`).
    if chord.ends_with("++") || chord == "+" {
        parts.truncate(parts.len().saturating_sub(2));
        parts.push("+");
    }
    let name = parts.pop().filter(|n| !n.is_empty()).ok_or("empty key")?;
    let mut flags = NSEventModifierFlags::empty();
    for m in parts {
        flags |= match m {
            "Shift" => NSEventModifierFlags::Shift,
            "Control" | "Ctrl" => NSEventModifierFlags::Control,
            "Alt" | "Option" => NSEventModifierFlags::Option,
            "Meta" | "Cmd" | "Command" => NSEventModifierFlags::Command,
            other => return Err(format!("unknown modifier `{other}`")),
        };
    }
    let mut key = if let Some((code, ch)) = named(name) {
        Key {
            code,
            chars: ch.into(),
            base: ch.into(),
            flags: NSEventModifierFlags::empty(),
        }
    } else {
        let mut chars = name.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return Err(format!("unknown key `{name}`"));
        };
        char_key(c).ok_or_else(|| format!("no key for `{name}` on a US layout"))?
    };
    key.flags |= flags;
    if flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control) {
        // With ⌘ / ⌃, AppKit reports the unmodified character.
        key.chars = key.base.clone();
    }
    Ok(key)
}

/// Sends one stroke to the web view. The caller waits for the page to process it before sending the next.
/// The modifier keys, in the order a hand puts them down for a chord, each with its (left) key's code.
const MODIFIERS: [(NSEventModifierFlags, u16); 4] = [
    (NSEventModifierFlags::Control, 59),
    (NSEventModifierFlags::Option, 58),
    (NSEventModifierFlags::Shift, 56),
    (NSEventModifierFlags::Command, 55),
];

/// The modifier keys of `flags` (a key's flags may say more: the function-key bit of an arrow).
pub fn modifiers_of(flags: NSEventModifierFlags) -> NSEventModifierFlags {
    MODIFIERS
        .iter()
        .filter(|(m, _)| flags.contains(*m))
        .fold(NSEventModifierFlags::empty(), |all, (m, _)| all | *m)
}

/// A key's up half as the modifiers held when it comes up (`held`) make it: their flags, and its characters with them
/// or without. A capital whose Shift came up first comes up as its small letter, as from a keyboard.
pub fn up_half(k: &Key, held: NSEventModifierFlags) -> Key {
    let own = modifiers_of(k.flags);
    let mut flags = k.flags;
    flags.remove(own);
    flags.insert(held);
    Key {
        code: k.code,
        chars: if held.contains(own) {
            k.chars.clone()
        } else {
            k.base.clone()
        },
        base: k.base.clone(),
        flags,
    }
}

/// A modifier key goes down or comes up: `code` is its key, `flags` every modifier held once it has.
pub fn send_modifier(wv: &WKWebView, code: u16, flags: NSEventModifierFlags) -> Result<(), String> {
    crate::native_ui::agent_input();
    let window = wv.window().ok_or("page is not in a window")?;
    let timestamp = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    remember(timestamp);
    let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::FlagsChanged,
        NSPoint::new(0.0, 0.0),
        flags,
        timestamp,
        window.windowNumber(),
        None,
        &NSString::from_str(""),
        &NSString::from_str(""),
        false,
        code,
    )
    .ok_or("could not create a key event")?;
    unsafe {
        let _: () = msg_send![wv, flagsChanged: &*ev];
    }
    Ok(())
}

fn remember(timestamp: f64) {
    SENT.with(|s| {
        let mut s = s.borrow_mut();
        s.push_back(timestamp.to_bits());
        while s.len() > 256 {
            s.pop_front();
        }
    });
}

/// Which half of a key stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    /// The key goes down (an inserted text goes in whole here).
    Down,
    /// It comes up again, a moment later: a finger rests on a key (nothing for an inserted text).
    Up,
}

thread_local! {
    /// When the last key events of ours were made (their timestamps, bit for bit): how `is_ours` knows one again.
    static SENT: std::cell::RefCell<std::collections::VecDeque<u64>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Whether a key event with this timestamp is one `send` made. A page reads an event's time, so ours carry the real
/// one, like a keyboard's; no two events of a real keyboard and of ours are made in the same instant.
pub fn is_ours(timestamp: f64) -> bool {
    SENT.with(|s| s.borrow().contains(&timestamp.to_bits()))
}

pub fn send(wv: &WKWebView, stroke: &Stroke, half: Half) -> Result<(), String> {
    crate::native_ui::agent_input();
    match stroke {
        Stroke::Insert(text) => {
            if half == Half::Down {
                unsafe {
                    let _: () = msg_send![wv, insertText: &*NSString::from_str(text)];
                }
            }
            Ok(())
        }
        Stroke::Key(k) => {
            let window = wv.window().ok_or("page is not in a window")?;
            let ty = if half == Half::Down {
                NSEventType::KeyDown
            } else {
                NSEventType::KeyUp
            };
            // Remembered by its time: one WebKit sends back unhandled is dropped in `sendEvent:` and never reaches
            // the user's window.
            let timestamp = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
            remember(timestamp);
            let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                ty,
                NSPoint::new(0.0, 0.0),
                k.flags,
                timestamp,
                window.windowNumber(),
                None,
                &NSString::from_str(&k.chars),
                &NSString::from_str(&k.base),
                false,
                k.code,
            )
            .ok_or("could not create a key event")?;
            unsafe {
                if half == Half::Down {
                    let _: () = msg_send![wv, keyDown: &*ev];
                } else {
                    let _: () = msg_send![wv, keyUp: &*ev];
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_splits_into_keys_and_insert_runs() {
        let s = strokes_for_text_on("Hi é✓!", None);
        assert_eq!(s.len(), 5);
        assert!(
            matches!(&s[0], Stroke::Key(k) if k.chars == "H" && k.base == "h" && k.flags == NSEventModifierFlags::Shift)
        );
        assert!(matches!(&s[2], Stroke::Key(k) if k.code == 49));
        assert_eq!(s[3], Stroke::Insert("é✓".into()));
        assert!(matches!(&s[4], Stroke::Key(k) if k.base == "1" && k.code == 18));
    }

    #[test]
    fn typed_text_follows_the_layout_where_it_types_a_character() {
        use crate::keyboard::{TypedKey, TypingMap};
        let layout: TypingMap = [
            (
                '@',
                TypedKey {
                    code: 12,
                    shift: false,
                    option: true,
                    base: 'q',
                },
            ),
            (
                'i',
                TypedKey {
                    code: 39,
                    shift: false,
                    option: false,
                    base: 'i',
                },
            ),
        ]
        .into_iter()
        .collect();
        let s = strokes_for_text_on("i@x✓", Some(&layout));
        assert!(
            matches!(&s[0], Stroke::Key(k) if k.code == 39 && k.chars == "i" && k.flags.is_empty())
        );
        assert!(
            matches!(&s[1], Stroke::Key(k) if k.code == 12 && k.chars == "@" && k.base == "q" && k.flags == NSEventModifierFlags::Option)
        );
        // Not in the layout: as before (the US key, or inserted).
        assert!(matches!(&s[2], Stroke::Key(k) if k.code == 7));
        assert_eq!(s[3], Stroke::Insert("✓".into()));
    }

    #[test]
    fn a_key_comes_up_as_the_modifiers_held_then_make_it() {
        use NSEventModifierFlags as F;
        assert_eq!(modifiers_of(F::Shift | F::Function), F::Shift);
        let capital = char_key('A').unwrap();
        // Shift still down: the capital; Shift up first: the small letter, as a keyboard sends it.
        let up = up_half(&capital, F::Shift);
        assert_eq!((up.chars.as_str(), up.flags), ("A", F::Shift));
        let up = up_half(&capital, F::empty());
        assert_eq!((up.chars.as_str(), up.flags), ("a", F::empty()));
        // A key's own bits that aren't modifiers (an arrow's function-key bit) stay.
        let arrow = Key {
            code: 125,
            chars: "\u{f701}".into(),
            base: "\u{f701}".into(),
            flags: F::Shift | F::Function,
        };
        assert_eq!(up_half(&arrow, F::empty()).flags, F::Function);
        assert_eq!(up_half(&arrow, F::Shift).flags, F::Shift | F::Function);
    }

    #[test]
    fn chords() {
        let k = parse_chord("Shift+Tab").unwrap();
        assert_eq!((k.code, k.flags), (48, NSEventModifierFlags::Shift));
        let k = parse_chord("Meta+a").unwrap();
        assert_eq!((k.code, k.chars.as_str()), (0, "a"));
        assert!(k.flags.contains(NSEventModifierFlags::Command));
        assert_eq!(parse_chord("Enter").unwrap().chars, "\r");
        assert!(parse_chord("Hyper+x").is_err());
        assert!(parse_chord("F13").is_err());
    }
}

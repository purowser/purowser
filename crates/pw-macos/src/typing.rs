//! A typist's rhythm. Every event of a typed text is planned before the first goes out, from durations drawn the
//! way a person's fall: gaps with a floor and a long tail, longer at a word's start, around marks and digits and
//! after a capital; holds by the kind of key; a key still down as the next goes down only where a hand rolls (a
//! letter into a space or into the next letter, at the shorter gaps), two at most; Shift down a moment before its
//! key and mostly up while that key is still down; Option up after its key. The sender plays the plan in order and
//! still waits for the page to hear each event before the next.

use crate::keys::Stroke;
use objc2_app_kit::NSEventModifierFlags as Flags;

/// A duration in milliseconds drawn around a median: never below `least`, with a long right tail (a shifted
/// lognormal), so no draw piles up at a bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spread {
    pub least: f64,
    pub median: f64,
    pub sigma: f64,
}

impl Spread {
    const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    const fn new(least: f64, median: f64, sigma: f64) -> Self {
        Self {
            least,
            median,
            sigma,
        }
    }

    /// The duration at `z`, a standard normal draw; at most six times the median's distance above `least`.
    fn at(self, z: f64) -> f64 {
        if self.median <= 0.0 {
            return 0.0;
        }
        self.least + (self.median - self.least) * (self.sigma * z).exp().min(6.0)
    }
}

/// What kind of key a stroke is, for how long it is held (`Rhythm::hold`) and where it sits in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Letter,
    Capital,
    Space,
    Digit,
    /// Any other character a key types.
    Mark,
    /// Enter, Tab, Backspace, an arrow, any named key or a chord with Command or Control.
    Control,
    /// Text that goes in without a key (no key-up).
    Insert,
}

/// Where a key sits relative to the one before it, for its gap (`Rhythm::factor`) and whether the two may roll
/// (`Rhythm::roll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    InWord,
    IntoSpace,
    WordStart,
    IntoMark,
    AfterMark,
    Digits,
    AfterCapital,
}

const NEVER: f64 = f64::NEG_INFINITY;

/// How a pace types: every duration in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rhythm {
    /// From one key going down to the next, within a word.
    pub gap: Spread,
    /// The gap's median times this, by where the key sits (`Ctx`: in a word, into a space, a word's start, into a
    /// mark, after a mark, among digits, after a capital).
    pub factor: [f64; 7],
    /// The chance of a longer pause before a key: within a word, and at a word's start or after a mark.
    pub pause: (f64, f64),
    /// How much longer that pause is.
    pub pause_factor: Spread,
    /// How long a key stays down, by kind (`Class`: letter, capital, space, digit, mark, control).
    pub hold: [Spread; 6],
    /// The longest a key stays down.
    pub hold_cap: f64,
    /// Whether the last key is still down as this one goes down: when a normal draw tied to the gap's own falls
    /// below this, by where the key sits (`NEVER`: never there).
    pub roll: [f64; 7],
    /// How loosely that draw follows the gap's.
    pub roll_soft: f64,
    /// The longest a rolling key is down before the next goes down.
    pub roll_cap: f64,
    /// How long two keys that roll are down together.
    pub overlap: Spread,
    /// From a key coming up to the next going down, where they don't roll.
    pub flight: Spread,
    /// The shortest a key is held when it comes up early for the next.
    pub floor: Spread,
    /// Shift goes down this long before its key.
    pub shift_lead: Spread,
    /// And comes up this long after its key went down, mostly while that key is still down.
    pub shift_up: Spread,
    /// From a key coming up to a modifier going down for the next.
    pub modifier_after_key: Spread,
    /// Option, Command and Control go down this long before their key.
    pub option_lead: Spread,
    /// And come up this long after their key came up.
    pub option_up: Spread,
    /// From then to the next key.
    pub after_option: Spread,
    /// Between the modifiers of a chord.
    pub chord: Spread,
}

impl Rhythm {
    /// Every event at once, in order: the instant pace.
    pub const NONE: Self = Self {
        gap: Spread::ZERO,
        factor: [1.0; 7],
        pause: (0.0, 0.0),
        pause_factor: Spread::ZERO,
        hold: [Spread::ZERO; 6],
        hold_cap: 0.0,
        roll: [NEVER; 7],
        roll_soft: 0.0,
        roll_cap: 0.0,
        overlap: Spread::ZERO,
        flight: Spread::ZERO,
        floor: Spread::ZERO,
        shift_lead: Spread::ZERO,
        shift_up: Spread::ZERO,
        modifier_after_key: Spread::ZERO,
        option_lead: Spread::ZERO,
        option_up: Spread::ZERO,
        after_option: Spread::ZERO,
        chord: Spread::ZERO,
    };

    /// A quick typist: a person's holds and the shape of their gaps at about twice their speed, about one key in
    /// eight still down as the next goes down.
    pub const QUICK: Self = Self {
        gap: Spread::new(35.0, 82.0, 0.65),
        factor: [1.0, 1.05, 1.29, 1.25, 1.40, 1.40, 1.27],
        pause: (0.03, 0.10),
        pause_factor: Spread::new(1.3, 1.9, 0.30),
        hold: [
            Spread::new(30.0, 84.0, 0.40),
            Spread::new(30.0, 100.0, 0.35),
            Spread::new(30.0, 76.0, 0.30),
            Spread::new(30.0, 78.0, 0.38),
            Spread::new(30.0, 84.0, 0.35),
            Spread::new(30.0, 76.0, 0.30),
        ],
        hold_cap: 300.0,
        roll: [-1.31, -0.28, NEVER, -0.94, NEVER, NEVER, -0.94],
        roll_soft: 0.5,
        roll_cap: 200.0,
        overlap: Spread::new(3.0, 26.0, 0.80),
        flight: Spread::new(4.0, 14.0, 0.60),
        floor: Spread::new(45.0, 72.0, 0.30),
        shift_lead: Spread::new(70.0, 140.0, 0.40),
        shift_up: Spread::new(20.0, 70.0, 0.45),
        modifier_after_key: Spread::new(15.0, 40.0, 0.50),
        option_lead: Spread::new(50.0, 90.0, 0.35),
        option_up: Spread::new(15.0, 45.0, 0.35),
        after_option: Spread::new(15.0, 40.0, 0.45),
        chord: Spread::new(10.0, 30.0, 0.40),
    };

    /// A person typing in Safari, as measured.
    pub const PERSON: Self = Self {
        gap: Spread::new(30.0, 186.0, 0.45),
        factor: [1.0, 1.07, 1.41, 1.34, 1.57, 1.57, 1.37],
        pause: (0.05, 0.12),
        pause_factor: Spread::new(1.3, 2.0, 0.30),
        hold: [
            Spread::new(30.0, 94.0, 0.45),
            Spread::new(30.0, 118.0, 0.35),
            Spread::new(30.0, 80.0, 0.30),
            Spread::new(30.0, 80.0, 0.45),
            Spread::new(30.0, 95.0, 0.40),
            Spread::new(30.0, 78.0, 0.30),
        ],
        hold_cap: 300.0,
        roll: [-1.26, -0.23, NEVER, -0.49, NEVER, NEVER, -0.59],
        roll_soft: 0.5,
        roll_cap: 250.0,
        overlap: Spread::new(3.0, 28.0, 0.80),
        flight: Spread::new(8.0, 40.0, 0.60),
        floor: Spread::new(45.0, 80.0, 0.30),
        shift_lead: Spread::new(120.0, 236.0, 0.55),
        shift_up: Spread::new(25.0, 87.0, 0.50),
        modifier_after_key: Spread::new(80.0, 175.0, 0.30),
        option_lead: Spread::new(70.0, 125.0, 0.25),
        option_up: Spread::new(25.0, 62.0, 0.25),
        after_option: Spread::new(50.0, 112.0, 0.25),
        chord: Spread::new(15.0, 45.0, 0.45),
    };

    /// Whether keys may ever roll at this pace.
    pub fn rolls(&self) -> bool {
        self.roll.iter().any(|z| z.is_finite())
    }

    /// No time between events: everything goes out at once, in the order a hand would make it.
    fn instant(&self) -> bool {
        self.gap.median <= 0.0
    }
}

/// One event of the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// A modifier key goes down or comes up: its key code, which modifier it is, and every modifier held after.
    Modifier {
        code: u16,
        which: Flags,
        flags: Flags,
    },
    /// Stroke `i` goes down (an inserted text goes in).
    Down(usize),
    /// Stroke `i` comes up.
    Up(usize),
}

/// An event and when it goes out, in milliseconds from the first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Planned {
    pub at: f64,
    pub step: Step,
}

/// The modifiers in the order a hand puts them down for a chord, each with its left key's code.
const MODIFIERS: [(Flags, u16); 4] = [
    (Flags::Control, 59),
    (Flags::Option, 58),
    (Flags::Shift, 56),
    (Flags::Command, 55),
];
const RIGHT_OPTION: u16 = 61;
/// Keys a left hand types (US key codes: the number row from 1 to 5, Q to T, A to G, Z to B, the key left of 1 and
/// the ISO key beside Shift). Option for a character on one of them goes down on the right, as a hand reaches it.
const LEFT_HAND: [u16; 22] = [
    18, 19, 20, 21, 23, 50, 10, 12, 13, 14, 15, 17, 0, 1, 2, 3, 5, 6, 7, 8, 9, 11,
];
/// Shift comes up at least this long after its key went down.
const SHIFT_AFTER_KEY: f64 = 15.0;
/// A key cut short for two-at-most stays down at least this long after the next went down.
const SECOND_KEY: f64 = 4.0;

/// What the plan needs of a stroke.
#[derive(Debug, Clone, Copy)]
struct Info {
    class: Class,
    code: u16,
    /// The modifiers it is typed with.
    mods: Flags,
    /// A chord (Command, Control or a named key): its modifiers come up after it, all of them.
    chord: bool,
    /// The key Option goes down on for it.
    option_code: u16,
}

fn info_of(stroke: &Stroke) -> Info {
    let Stroke::Key(k) = stroke else {
        return Info {
            class: Class::Insert,
            code: u16::MAX,
            mods: Flags::empty(),
            chord: false,
            option_code: MODIFIERS[1].1,
        };
    };
    let mods = crate::keys::modifiers_of(k.flags);
    let mut chars = k.chars.chars();
    let one = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    let named = one.is_none_or(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c));
    let chord = named || mods.intersects(Flags::Command | Flags::Control);
    let class = match one {
        _ if chord => Class::Control,
        Some(' ') => Class::Space,
        Some(c) if c.is_ascii_digit() => Class::Digit,
        Some(c) if c.is_alphabetic() && c.is_uppercase() => Class::Capital,
        Some(c) if c.is_alphabetic() => Class::Letter,
        _ => Class::Mark,
    };
    let option_code = if !chord && LEFT_HAND.contains(&k.code) {
        RIGHT_OPTION
    } else {
        MODIFIERS[1].1
    };
    Info {
        class,
        code: k.code,
        mods,
        chord,
        option_code,
    }
}

/// Like a mark, for where keys sit: a key that does something, text that goes in without one.
fn marklike(class: Class) -> bool {
    matches!(class, Class::Mark | Class::Control | Class::Insert)
}

fn context(prev: &Info, cur: &Info) -> Ctx {
    if prev.class == Class::Capital {
        Ctx::AfterCapital
    } else if prev.mods.contains(Flags::Option) {
        Ctx::AfterMark
    } else if marklike(cur.class) {
        Ctx::IntoMark
    } else if marklike(prev.class) {
        Ctx::AfterMark
    } else if cur.class == Class::Space {
        Ctx::IntoSpace
    } else if prev.class == Class::Space {
        Ctx::WordStart
    } else if prev.class == Class::Digit || cur.class == Class::Digit {
        Ctx::Digits
    } else {
        Ctx::InWord
    }
}

/// A standard normal draw from two uniform ones (`rnd` gives `0..1`).
fn normal(rnd: &mut dyn FnMut() -> f64) -> f64 {
    let u = rnd().max(f64::MIN_POSITIVE);
    let v = rnd();
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}

fn hold_of(r: &Rhythm, class: Class) -> Spread {
    r.hold[match class {
        Class::Letter => 0,
        Class::Capital => 1,
        Class::Space => 2,
        Class::Digit => 3,
        Class::Mark => 4,
        Class::Control | Class::Insert => 5,
    }]
}

/// A modifier going down or coming up, before the order of the plan is known.
#[derive(Debug, Clone, Copy)]
struct ModEvent {
    at: f64,
    down: bool,
    which: Flags,
    code: u16,
}

/// Every event of `strokes` at rhythm `r`, in the order they go out. `may_overlap`: keys may roll at all (not into a
/// field that takes a character or few). `rnd` gives numbers in `0..1`.
pub fn plan(
    strokes: &[Stroke],
    r: &Rhythm,
    may_overlap: bool,
    rnd: &mut dyn FnMut() -> f64,
) -> Vec<Planned> {
    let info: Vec<Info> = strokes.iter().map(info_of).collect();
    if r.instant() {
        return in_order(&info);
    }
    let n = info.len();
    let (mut down, mut up) = (vec![0.0f64; n], vec![0.0f64; n]);
    let mut mods: Vec<ModEvent> = Vec::new();
    // The modifiers held, in the order they went down, with their keys; the last stroke typed with them.
    let mut held: Vec<(Flags, u16)> = Vec::new();
    let mut last_with = 0usize;
    for (i, me) in info.iter().enumerate() {
        // (a) When the stroke's first event goes out: a gap after the last key went down.
        let mut z = 0.0;
        let mut t = 0.0;
        if i > 0 {
            let cx = context(&info[i - 1], me);
            z = normal(rnd);
            let gap = Spread {
                median: r.gap.median * r.factor[cx as usize],
                ..r.gap
            };
            let mut g = gap.at(z);
            let chance = if matches!(cx, Ctx::WordStart | Ctx::AfterMark) {
                r.pause.1
            } else {
                r.pause.0
            };
            if rnd() < chance {
                g *= r.pause_factor.at(normal(rnd));
            }
            t = down[i - 1] + g;
        }
        // (b) A modifier this stroke isn't typed with comes up first: Shift while its key is mostly still down,
        // Option and a chord's modifiers after theirs came up.
        let going: Vec<(Flags, u16)> = held
            .iter()
            .rev()
            .filter(|(m, _)| !me.mods.contains(*m))
            .copied()
            .collect();
        if !going.is_empty() {
            let j = last_with;
            let mut after_key: Option<f64> = None;
            for (which, code) in going {
                let at = if which == Flags::Shift && !info[j].chord {
                    let mut at = down[j] + r.shift_up.at(normal(rnd));
                    let fl = r.flight.at(normal(rnd));
                    if at + fl > t {
                        if t - fl >= down[j] + SHIFT_AFTER_KEY {
                            at = t - fl;
                        } else {
                            t = at + fl;
                        }
                    }
                    at
                } else {
                    let at = match after_key {
                        None => up[j] + r.option_up.at(normal(rnd)),
                        Some(before) => before + r.chord.at(normal(rnd)),
                    };
                    after_key = Some(at);
                    t = t.max(at + r.after_option.at(normal(rnd)));
                    at
                };
                mods.push(ModEvent {
                    at,
                    down: false,
                    which,
                    code,
                });
                held.retain(|(m, _)| *m != which);
            }
        }
        // (c) Two keys down at most: the one before last is up a moment before this one's first event.
        if i > 1 && up[i - 2] > t - r.flight.least {
            let cut = (down[i - 1] + SECOND_KEY).max(t - r.flight.at(normal(rnd)));
            up[i - 2] = up[i - 2].min(cut);
            if up[i - 2] > t - r.flight.least {
                t = up[i - 2] + r.flight.least;
            }
        }
        // (d) The last key rolls into this one (a hand's short gaps, where it rolls), or is up before this one's
        // first event, held no shorter than a floor.
        let wanted = |m: &Flags| !held.iter().any(|(h, _)| h == m);
        let pressing: Vec<(Flags, u16)> = MODIFIERS
            .iter()
            .filter(|(m, _)| me.mods.contains(*m) && wanted(m))
            .map(|&(m, code)| {
                (
                    m,
                    if m == Flags::Option {
                        me.option_code
                    } else {
                        code
                    },
                )
            })
            .collect();
        if i > 0 && info[i - 1].class != Class::Insert {
            let prev = &info[i - 1];
            let cx = context(prev, me);
            let can = may_overlap
                && pressing.is_empty()
                && me.mods.is_empty()
                && matches!(me.class, Class::Letter | Class::Space | Class::Mark)
                && matches!(prev.class, Class::Letter | Class::Capital)
                && prev.code != me.code
                && r.roll[cx as usize].is_finite();
            let rolls = can && z + r.roll_soft * normal(rnd) < r.roll[cx as usize];
            let overlap = if rolls {
                r.overlap.at(normal(rnd))
            } else {
                0.0
            };
            if rolls && t - down[i - 1] + overlap <= r.roll_cap {
                up[i - 1] = up[i - 1].max(t + overlap);
            } else {
                let mut fl = r.flight.at(normal(rnd));
                if !pressing.is_empty() {
                    fl = fl.max(r.modifier_after_key.at(normal(rnd)));
                }
                let latest = t - fl;
                if up[i - 1] > latest {
                    let floor = r.floor.at(normal(rnd));
                    if latest - down[i - 1] >= floor {
                        up[i - 1] = latest;
                    } else {
                        up[i - 1] = up[i - 1].min(down[i - 1] + floor);
                        t = t.max(up[i - 1] + fl);
                    }
                }
            }
        }
        // (e) A modifier it is typed with goes down first (a chord's one after another), the key after it.
        down[i] = t;
        if !pressing.is_empty() {
            let mut at = t;
            let mut lead = r.option_lead;
            for (k, &(which, code)) in pressing.iter().enumerate() {
                if k > 0 {
                    at += r.chord.at(normal(rnd));
                }
                mods.push(ModEvent {
                    at,
                    down: true,
                    which,
                    code,
                });
                held.push((which, code));
                lead = if which == Flags::Shift {
                    r.shift_lead
                } else {
                    r.option_lead
                };
            }
            down[i] = at + lead.at(normal(rnd));
        }
        if !me.mods.is_empty() {
            last_with = i;
        }
        // (f) How long it stays down.
        up[i] = if me.class == Class::Insert {
            down[i]
        } else {
            down[i] + hold_of(r, me.class).at(normal(rnd)).min(r.hold_cap)
        };
    }
    // What is still held comes up after the last key typed with it.
    let j = last_with;
    let mut after_key: Option<f64> = None;
    for &(which, code) in held.iter().rev() {
        let at = if which == Flags::Shift && !info[j].chord {
            down[j] + r.shift_up.at(normal(rnd))
        } else {
            let at = match after_key {
                None => up[j] + r.option_up.at(normal(rnd)),
                Some(before) => before + r.chord.at(normal(rnd)),
            };
            after_key = Some(at);
            at
        };
        mods.push(ModEvent {
            at,
            down: false,
            which,
            code,
        });
    }
    // In time order; at the same time a modifier goes down before a key, a key goes down before one comes up.
    let mut events: Vec<(f64, u8, Step)> = Vec::with_capacity(mods.len() + 2 * n);
    for m in &mods {
        let step = Step::Modifier {
            code: m.code,
            which: m.which,
            flags: Flags::empty(),
        };
        events.push((m.at, if m.down { 0 } else { 3 }, step));
    }
    for (i, me) in info.iter().enumerate() {
        events.push((down[i], 1, Step::Down(i)));
        if me.class != Class::Insert {
            events.push((up[i], 2, Step::Up(i)));
        }
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    with_flags(events.into_iter().map(|(at, _, step)| Planned { at, step }))
}

/// The instant pace: for each stroke the modifiers it needs (those it doesn't come up first, last down first), the
/// key down and up; at the end what is still held comes up. All at time 0.
fn in_order(info: &[Info]) -> Vec<Planned> {
    let mut out = Vec::new();
    let mut held: Vec<(Flags, u16)> = Vec::new();
    let modifier = |code, which| Planned {
        at: 0.0,
        step: Step::Modifier {
            code,
            which,
            flags: Flags::empty(),
        },
    };
    for (i, me) in info.iter().enumerate() {
        for &(which, code) in held.iter().rev() {
            if !me.mods.contains(which) {
                out.push(modifier(code, which));
            }
        }
        held.retain(|(m, _)| me.mods.contains(*m));
        for &(which, code) in &MODIFIERS {
            if me.mods.contains(which) && !held.iter().any(|(m, _)| *m == which) {
                let code = if which == Flags::Option {
                    me.option_code
                } else {
                    code
                };
                out.push(modifier(code, which));
                held.push((which, code));
            }
        }
        out.push(Planned {
            at: 0.0,
            step: Step::Down(i),
        });
        if me.class != Class::Insert {
            out.push(Planned {
                at: 0.0,
                step: Step::Up(i),
            });
        }
    }
    for &(which, code) in held.iter().rev() {
        out.push(modifier(code, which));
    }
    with_flags(out)
}

/// Fills in each modifier event's `flags`: every modifier held once it has gone down or come up.
fn with_flags(events: impl IntoIterator<Item = Planned>) -> Vec<Planned> {
    let mut held = Flags::empty();
    events
        .into_iter()
        .map(|mut p| {
            if let Step::Modifier { which, flags, .. } = &mut p.step {
                if held.contains(*which) {
                    held.remove(*which);
                } else {
                    held.insert(*which);
                }
                *flags = held;
            }
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::strokes_for_text_on;

    const CORPUS: &str = "The quick brown fox jumps over the lazy dog. Alex Doe, alex.doe@example.com NW-2785 rust engineer berlin. ";

    fn seeded(seed: u64) -> impl FnMut() -> f64 {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// A plan replayed: when each stroke went down and came up, the modifier events, and every check that holds
    /// for any plan.
    struct Played {
        down: Vec<f64>,
        up: Vec<Option<f64>>,
        /// (time, modifier, down, code)
        mods: Vec<(f64, Flags, bool, u16)>,
        /// For each stroke: whether a modifier went down for it, and when the first did.
        pressed_for: Vec<Option<f64>>,
        overlaps: Vec<usize>,
    }

    fn play(strokes: &[Stroke], plan: &[Planned]) -> Played {
        let n = strokes.len();
        let info: Vec<Info> = strokes.iter().map(info_of).collect();
        let (mut down, mut up) = (vec![f64::NAN; n], vec![None; n]);
        let mut mods = Vec::new();
        let mut pressed_for = vec![None; n];
        let mut held = Flags::empty();
        let mut keys_down: Vec<usize> = Vec::new();
        let mut last_at = f64::NEG_INFINITY;
        let mut next_key = 0usize;
        for p in plan {
            assert!(p.at >= last_at, "events go out in time order");
            last_at = p.at;
            match p.step {
                Step::Modifier { code, which, flags } => {
                    let goes_down = !held.contains(which);
                    if goes_down {
                        held.insert(which);
                        assert!(
                            keys_down.is_empty(),
                            "a modifier goes down while no key is down"
                        );
                        if pressed_for[next_key].is_none() {
                            pressed_for[next_key] = Some(p.at);
                        }
                    } else {
                        held.remove(which);
                    }
                    assert_eq!(flags, held);
                    mods.push((p.at, which, goes_down, code));
                }
                Step::Down(i) => {
                    assert_eq!(i, next_key, "strokes go down in order");
                    next_key += 1;
                    assert_eq!(
                        held, info[i].mods,
                        "a key goes down with exactly its modifiers held"
                    );
                    down[i] = p.at;
                    if info[i].class != Class::Insert {
                        keys_down.push(i);
                        assert!(keys_down.len() <= 2, "two keys down at most");
                    }
                }
                Step::Up(i) => {
                    assert!(down[i] <= p.at, "a key comes up after it went down");
                    keys_down.retain(|k| *k != i);
                    up[i] = Some(p.at);
                }
            }
        }
        assert!(held.is_empty(), "every modifier comes up");
        assert!(keys_down.is_empty(), "every key comes up");
        let mut overlaps = Vec::new();
        for i in 1..n {
            if let Some(u) = up[i - 1]
                && u > down[i]
            {
                let (prev, me) = (&info[i - 1], &info[i]);
                assert!(
                    matches!(prev.class, Class::Letter | Class::Capital),
                    "only a letter rolls"
                );
                assert!(me.mods.is_empty() && prev.code != me.code);
                overlaps.push(i);
            }
        }
        Played {
            down,
            up,
            mods,
            pressed_for,
            overlaps,
        }
    }

    fn median(mut v: Vec<f64>) -> f64 {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    fn quantile(mut v: Vec<f64>, q: f64) -> f64 {
        v.sort_by(f64::total_cmp);
        v[((v.len() - 1) as f64 * q) as usize]
    }

    struct Stats {
        rolled: f64,
        hold_median: f64,
        holds: (f64, f64),
        in_word_gap: f64,
        least_gap: f64,
        spread: f64,
        shift_lead: f64,
        least_shift_lead: f64,
        shift_up_first: f64,
    }

    fn stats(r: &Rhythm, seed: u64) -> Stats {
        let strokes = strokes_for_text_on(&CORPUS.repeat(40), None);
        let info: Vec<Info> = strokes.iter().map(info_of).collect();
        let p = play(&strokes, &plan(&strokes, r, true, &mut seeded(seed)));
        let holds: Vec<f64> = (0..strokes.len())
            .filter_map(|i| p.up[i].map(|u| u - p.down[i]))
            .collect();
        let gaps: Vec<f64> = (1..strokes.len())
            .map(|i| p.down[i] - p.down[i - 1])
            .collect();
        let in_word: Vec<f64> = (1..strokes.len())
            .filter(|&i| context(&info[i - 1], &info[i]) == Ctx::InWord)
            .map(|i| p.down[i] - p.down[i - 1])
            .collect();
        // Shift for a capital: from it going down to the capital going down; whether it came up before the capital
        // did, where it went down for that one capital alone.
        let mut leads = Vec::new();
        let (mut single, mut first) = (0, 0);
        for i in 0..strokes.len() {
            let Some(pressed) = p.pressed_for[i] else {
                continue;
            };
            if info[i].class != Class::Capital {
                continue;
            }
            leads.push(p.down[i] - pressed);
            let alone = info.get(i + 1).is_none_or(|n| n.class != Class::Capital);
            if alone {
                single += 1;
                let shift_up = p
                    .mods
                    .iter()
                    .find(|(at, m, down, _)| *m == Flags::Shift && !down && *at > p.down[i])
                    .map(|m| m.0)
                    .unwrap_or(f64::INFINITY);
                if shift_up < p.up[i].unwrap() {
                    first += 1;
                }
            }
        }
        Stats {
            rolled: p.overlaps.len() as f64 / (strokes.len() - 1) as f64,
            hold_median: median(holds.clone()),
            holds: (
                holds.iter().copied().fold(f64::INFINITY, f64::min),
                holds.iter().copied().fold(0.0, f64::max),
            ),
            in_word_gap: median(in_word),
            least_gap: gaps.iter().copied().fold(f64::INFINITY, f64::min),
            spread: quantile(gaps.clone(), 0.9) / quantile(gaps, 0.1),
            shift_lead: median(leads.clone()),
            least_shift_lead: leads.iter().copied().fold(f64::INFINITY, f64::min),
            shift_up_first: first as f64 / single as f64,
        }
    }

    /// How often Shift comes up before its lone capital does: a person measured in Safari let it go first for 7 of 10
    /// such capitals, a small sample, hence the room.
    const SHIFT_UP_FIRST: std::ops::RangeInclusive<f64> = 0.6..=0.9;

    #[test]
    fn a_quick_hand_types_with_a_typists_rhythm() {
        for seed in 1..=12 {
            let s = stats(&Rhythm::QUICK, seed);
            assert!((0.10..=0.16).contains(&s.rolled), "rolled {}", s.rolled);
            assert!(
                (70.0..=85.0).contains(&s.hold_median),
                "hold {}",
                s.hold_median
            );
            assert!(
                s.holds.0 >= 30.0 && s.holds.1 <= 300.0,
                "holds {:?}",
                s.holds
            );
            assert!(
                (85.0..=100.0).contains(&s.in_word_gap),
                "gap {}",
                s.in_word_gap
            );
            assert!(s.least_gap >= 35.0, "least gap {}", s.least_gap);
            assert!(s.spread >= 2.6, "p90/p10 {}", s.spread);
            assert!(
                (120.0..=160.0).contains(&s.shift_lead),
                "Shift lead {}",
                s.shift_lead
            );
            assert!(s.least_shift_lead >= 70.0);
            assert!(
                SHIFT_UP_FIRST.contains(&s.shift_up_first),
                "Shift up first {}",
                s.shift_up_first
            );
        }
    }

    #[test]
    fn a_person_types_as_measured() {
        for seed in 1..=12 {
            let s = stats(&Rhythm::PERSON, seed);
            assert!((0.10..=0.17).contains(&s.rolled), "rolled {}", s.rolled);
            assert!(
                (85.0..=105.0).contains(&s.hold_median),
                "hold {}",
                s.hold_median
            );
            assert!(
                s.holds.0 >= 30.0 && s.holds.1 <= 300.0,
                "holds {:?}",
                s.holds
            );
            assert!(
                (175.0..=205.0).contains(&s.in_word_gap),
                "gap {}",
                s.in_word_gap
            );
            assert!(s.spread >= 3.0, "p90/p10 {}", s.spread);
            assert!(
                (200.0..=275.0).contains(&s.shift_lead),
                "Shift lead {}",
                s.shift_lead
            );
            assert!(
                SHIFT_UP_FIRST.contains(&s.shift_up_first),
                "Shift up first {}",
                s.shift_up_first
            );
        }
    }

    #[test]
    fn capitals_in_a_row_share_one_shift() {
        let strokes = strokes_for_text_on("NW-2785 ABC x", None);
        let p = play(
            &strokes,
            &plan(&strokes, &Rhythm::QUICK, true, &mut seeded(7)),
        );
        let downs = p.mods.iter().filter(|m| m.1 == Flags::Shift && m.2).count();
        assert_eq!(downs, 2, "{:?}", p.mods);
    }

    #[test]
    fn option_goes_down_on_the_other_hand_and_comes_up_after_its_key() {
        use crate::keyboard::{TypedKey, TypingMap};
        let mut layout = TypingMap::new();
        for (c, code) in [('a', 0u16), ('e', 14), ('x', 7), ('l', 37), ('.', 47)] {
            layout.insert(
                c,
                TypedKey {
                    code,
                    shift: false,
                    option: false,
                    base: c,
                },
            );
        }
        layout.insert(
            '@',
            TypedKey {
                code: 12,
                shift: false,
                option: true,
                base: 'q',
            },
        );
        layout.insert(
            '¬',
            TypedKey {
                code: 37,
                shift: false,
                option: true,
                base: 'l',
            },
        );
        let strokes = strokes_for_text_on("alex@example.ex¬a", Some(&layout));
        for seed in 1..=50 {
            let p = play(
                &strokes,
                &plan(&strokes, &Rhythm::QUICK, true, &mut seeded(seed)),
            );
            for (i, at_code) in [(4usize, RIGHT_OPTION), (15, 58)] {
                let down = p
                    .mods
                    .iter()
                    .rfind(|m| m.1 == Flags::Option && m.2 && m.0 < p.down[i])
                    .unwrap();
                assert_eq!(down.3, at_code, "Option for a key on the other hand");
                let up = p
                    .mods
                    .iter()
                    .find(|m| m.1 == Flags::Option && !m.2 && m.0 > p.down[i])
                    .unwrap();
                assert_eq!(up.3, at_code, "Option comes up on the side it went down");
                assert!(
                    up.0 >= p.up[i].unwrap() + 15.0,
                    "Option comes up after its key"
                );
                assert!(up.0 < p.down[i + 1], "and before the next key");
            }
        }
    }

    #[test]
    fn a_chord_holds_its_modifiers_until_the_key_is_up() {
        let strokes = vec![Stroke::Key(
            crate::keys::parse_chord("Meta+Shift+z").unwrap(),
        )];
        let p = play(
            &strokes,
            &plan(&strokes, &Rhythm::QUICK, true, &mut seeded(3)),
        );
        let codes: Vec<(u16, bool)> = p.mods.iter().map(|m| (m.3, m.2)).collect();
        assert_eq!(codes, [(56, true), (55, true), (55, false), (56, false)]);
        let up = p.up[0].unwrap();
        assert!(p.mods.iter().filter(|m| !m.2).all(|m| m.0 > up));
    }

    #[test]
    fn the_instant_pace_sends_everything_at_once_in_order() {
        let strokes = strokes_for_text_on("Hi! AB", None);
        let steps = plan(&strokes, &Rhythm::NONE, true, &mut seeded(1));
        assert!(steps.iter().all(|p| p.at == 0.0));
        let shift = |down| Step::Modifier {
            code: 56,
            which: Flags::Shift,
            flags: if down { Flags::Shift } else { Flags::empty() },
        };
        let order: Vec<Step> = steps.iter().map(|p| p.step).collect();
        assert_eq!(
            order,
            [
                shift(true),
                Step::Down(0),
                Step::Up(0),
                shift(false),
                Step::Down(1),
                Step::Up(1),
                shift(true),
                Step::Down(2),
                Step::Up(2),
                shift(false),
                Step::Down(3),
                Step::Up(3),
                shift(true),
                Step::Down(4),
                Step::Up(4),
                Step::Down(5),
                Step::Up(5),
                shift(false),
            ]
        );
    }

    #[test]
    fn nothing_rolls_where_keys_may_not_overlap() {
        let strokes = strokes_for_text_on(&CORPUS.repeat(5), None);
        for seed in 1..=5 {
            let p = play(
                &strokes,
                &plan(&strokes, &Rhythm::QUICK, false, &mut seeded(seed)),
            );
            assert!(p.overlaps.is_empty());
        }
    }

    #[test]
    fn inserted_text_has_no_key_up_and_nothing_rolls_into_it() {
        let strokes = strokes_for_text_on("abé✓cd", None);
        assert!(matches!(strokes[2], Stroke::Insert(_)));
        let steps = plan(&strokes, &Rhythm::QUICK, true, &mut seeded(9));
        assert!(!steps.iter().any(|p| p.step == Step::Up(2)));
        let p = play(&strokes, &steps);
        assert!(p.up[1].unwrap() <= p.down[2]);
    }
}

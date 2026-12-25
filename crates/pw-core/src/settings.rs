//! The user's browser settings: the tab layout and the theme. `<profile>/settings.json`, read once at launch
//! and written off the main thread when changed. Each field is read on its own: a missing or unknown value takes
//! that field's default and leaves the others as they were, so older and newer files both load.

use std::collections::BTreeMap;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const FILE: &str = "settings.json";

/// Where the tabs are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabLayout {
    /// A row above the toolbar (the default).
    #[default]
    Top,
    /// A column on the left, the toolbar in the title band beside it.
    Left,
    /// A column on the right.
    Right,
}

impl TabLayout {
    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
    }
}

/// How tall the bars at the window's top are while the tabs are on top: the tab row, the toolbar and the address
/// field in it. Beside a column of tabs the toolbar is in the title band, whose height is the system's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarSize {
    /// The default.
    #[default]
    Compact,
    /// Taller tabs, a taller toolbar and a taller address field.
    Roomy,
}

/// A model of the assistant's and how hard it thinks, as the user chose them at one provider; `None`: the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantChoice {
    pub model: Option<String>,
    pub thinking: Option<String>,
}

/// Whether the built-in assistant may read the page it sits beside.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantRead {
    /// Never answered: the assistant says what it can do and asks, the first time it opens.
    #[default]
    Undecided,
    /// It asks each time, tab by tab.
    Ask,
    /// It reads without asking (pages with a sign-in or payment form still ask).
    Always,
}

/// Light or dark chrome (and the user's pages with it), or whatever the system uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// A color of the user's own choosing: sRGB bytes, `"#rrggbb"` in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(s: &str) -> Option<Self> {
        let hex = s.strip_prefix('#')?;
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Rgb(byte(0)?, byte(2)?, byte(4)?))
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom("not #rrggbb"))
    }
}

/// A theme color: for the accent and for the frame's tint. The fixed ones leave out purple and indigo (agents'
/// color) and red (failures); `Custom` is whatever the user picked, theirs to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Swatch {
    Blue,
    Green,
    Orange,
    Pink,
    Graphite,
    Custom(Rgb),
}

impl Swatch {
    pub const ALL: [Swatch; 5] = [
        Self::Blue,
        Self::Green,
        Self::Orange,
        Self::Pink,
        Self::Graphite,
    ];

    /// By its name ("green") or, for a color of the user's own, its `#rrggbb`.
    pub fn named(s: &str) -> Option<Self> {
        match Rgb::parse(s) {
            Some(rgb) => Some(Self::Custom(rgb)),
            None => parse::<Swatch>(s).filter(|s| !matches!(s, Self::Custom(_))),
        }
    }

    /// The name `named` reads back.
    pub fn name(self) -> String {
        match self {
            Self::Custom(rgb) => rgb.hex(),
            fixed => format!("{fixed:?}").to_lowercase(),
        }
    }
}

/// Parses a settings value by its name in the file ("dark", "green", "left").
pub fn parse<T: DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    pub tabs: TabLayout,
    /// A side column collapsed to icons.
    pub tabs_collapsed: bool,
    /// The height of the tab row and the toolbar with the tabs on top. A file without the key means compact.
    pub bars: BarSize,
    pub appearance: Appearance,
    /// `None`: the system's accent color.
    pub accent: Option<Swatch>,
    /// The window frame's tint; `None`: no tint.
    pub tint: Option<Swatch>,
    /// The window frame shows what is behind the window (the desktop picture, other windows), blurred. Off by
    /// default: the frame has a color of its own and takes none from behind it.
    pub translucent: bool,
    /// The user's pages can be inspected (View → Developer); off by default.
    pub web_inspector: bool,
    /// Agents may sign in with the user's saved passwords: typed by the browser on the sites the user allows,
    /// never seen by the agent. Off by default: agents reach only their own vault.
    pub share_passwords_with_agents: bool,
    /// Saved passwords fill in private windows. Off by default: a private window brings nothing of the profile's.
    pub private_passwords: bool,
    /// The user's answer to the built-in assistant reading the page beside it.
    pub assistant_read: AssistantRead,
    /// The model the assistant talks to, and how hard it thinks (its reasoning effort); `None`: the default.
    pub assistant_model: Option<String>,
    pub assistant_thinking: Option<String>,
    /// Which provider the assistant talks to (`chatgpt`, `anthropic`…); `None`: whichever can be reached.
    pub assistant_provider: Option<String>,
    /// The model and effort chosen at the other providers, for when the user goes back to one.
    pub assistant_choices: BTreeMap<String, AssistantChoice>,
    /// A page whose observers call each other without end is made to let go of its thread between turns, so its
    /// memory stays flat, and what looped is kept in the profile's logs. On by default. Kept under its own key: the
    /// old one (`loop_guard`) held the experiment's default (off), which every file wrote out; it is read no more.
    #[serde(rename = "guard_loops")]
    pub loop_guard: bool,
    /// A trackpad pinch magnifies the user's pages, scaled by the browser (the web view's own pinch stays off). On
    /// by default; a file without the key means on.
    pub pinch_zoom: bool,
    /// The interface's language (a language pack's code, `"tr"`); `None`: the Mac's own. In force when Purowser
    /// opens.
    pub language: Option<String>,
    /// View Source wraps long lines (its switch). On by default; a file without the key means on.
    pub source_wrap: bool,
    /// The Mac may change what is typed (spelling corrected, text replacements, smart quotes and dashes), as its
    /// Keyboard settings say. Off by default: what is typed stays as typed; a file without the key means off.
    pub typing_changes: bool,
    /// How long the journal of an agent's work is kept.
    pub journal_days: JournalAge,
}

/// How long the journal of an agent's work is kept: that many days after the last of it, or until the user deletes it.
/// In the file a number, or `"never"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalAge {
    Days(u32),
    Never,
}

impl Default for JournalAge {
    fn default() -> Self {
        JournalAge::Days(30)
    }
}

impl JournalAge {
    pub fn from_value(v: &serde_json::Value) -> Option<Self> {
        if v == "never" {
            return Some(JournalAge::Never);
        }
        let days = v.as_u64().and_then(|n| u32::try_from(n).ok());
        days.filter(|n| *n > 0).map(JournalAge::Days)
    }

    pub fn to_value(self) -> serde_json::Value {
        match self {
            JournalAge::Days(n) => n.into(),
            JournalAge::Never => "never".into(),
        }
    }
}

impl Serialize for JournalAge {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tabs: Default::default(),
            tabs_collapsed: false,
            bars: Default::default(),
            appearance: Default::default(),
            accent: None,
            tint: None,
            translucent: false,
            web_inspector: false,
            share_passwords_with_agents: false,
            private_passwords: false,
            assistant_read: Default::default(),
            assistant_model: None,
            assistant_thinking: None,
            assistant_provider: None,
            assistant_choices: BTreeMap::new(),
            loop_guard: true,
            pinch_zoom: true,
            language: None,
            source_wrap: true,
            typing_changes: false,
            journal_days: JournalAge::default(),
        }
    }
}

impl Settings {
    /// What the user chose at `provider`, whether or not the assistant talks to it now.
    pub fn choice_at(&self, provider: &str) -> AssistantChoice {
        if self.assistant_provider.as_deref() == Some(provider) {
            return AssistantChoice {
                model: self.assistant_model.clone(),
                thinking: self.assistant_thinking.clone(),
            };
        }
        self.assistant_choices
            .get(provider)
            .cloned()
            .unwrap_or_default()
    }

    /// The assistant talks to `provider` from now on, with what was chosen there last. Whether that changes anything.
    pub fn talk_to(&mut self, provider: &str) -> bool {
        if self.assistant_provider.as_deref() == Some(provider) {
            return false;
        }
        let there = self.assistant_choices.remove(provider).unwrap_or_default();
        let here = AssistantChoice {
            model: std::mem::replace(&mut self.assistant_model, there.model),
            thinking: std::mem::replace(&mut self.assistant_thinking, there.thinking),
        };
        if let Some(before) = self.assistant_provider.replace(provider.to_string())
            && here != AssistantChoice::default()
        {
            self.assistant_choices.insert(before, here);
        }
        true
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    /// Reads each field on its own (see the module docs); fails only when the file isn't a JSON object.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let obj = value.as_object().ok_or("settings: not an object")?;
        fn field<T: DeserializeOwned + Default>(
            obj: &serde_json::Map<String, serde_json::Value>,
            key: &str,
        ) -> T {
            obj.get(key)
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default()
        }
        Ok(Settings {
            tabs: field(obj, "tabs"),
            tabs_collapsed: field(obj, "tabs_collapsed"),
            bars: field(obj, "bars"),
            appearance: field(obj, "appearance"),
            accent: field(obj, "accent"),
            tint: field(obj, "tint"),
            translucent: field(obj, "translucent"),
            web_inspector: field(obj, "web_inspector"),
            share_passwords_with_agents: field(obj, "share_passwords_with_agents"),
            private_passwords: field(obj, "private_passwords"),
            assistant_read: field(obj, "assistant_read"),
            assistant_model: field(obj, "assistant_model"),
            assistant_thinking: field(obj, "assistant_thinking"),
            assistant_provider: field(obj, "assistant_provider"),
            assistant_choices: field(obj, "assistant_choices"),
            loop_guard: obj
                .get("guard_loops")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
            pinch_zoom: obj
                .get("pinch_zoom")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
            language: field(obj, "language"),
            source_wrap: obj
                .get("source_wrap")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
            typing_changes: field(obj, "typing_changes"),
            journal_days: obj
                .get("journal_days")
                .and_then(JournalAge::from_value)
                .unwrap_or_default(),
        })
    }

    /// Loads `<dir>/settings.json`; a missing or unreadable file gives the defaults (never fails).
    pub fn load(dir: &Path) -> Self {
        Self::read(dir).unwrap_or_default()
    }

    /// The same, and `None` for a file that is there and can't be read: what the user chose isn't known then.
    pub fn read(dir: &Path) -> Option<Self> {
        match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => Self::from_json(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Self::default()),
            Err(_) => None,
        }
    }

    /// Atomic write (call off the main thread).
    pub fn save_bytes(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::session::write_atomic(dir, FILE, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_round_trip() {
        let d = Settings::default();
        assert_eq!(
            (d.tabs, d.appearance, d.accent, d.tint),
            (TabLayout::Top, Appearance::System, None, None)
        );
        // The pinch is on unless the file says otherwise.
        assert!(d.pinch_zoom);
        assert!(d.loop_guard, "the loop guard is on by default");
        // A file of the experiment's days (its default written out as `loop_guard: false`) gets the guard; one
        // that turned it off under the key of today keeps it off.
        assert!(
            Settings::from_json(br#"{"loop_guard":false}"#)
                .unwrap()
                .loop_guard
        );
        assert!(
            !Settings::from_json(br#"{"guard_loops":false}"#)
                .unwrap()
                .loop_guard
        );
        assert!(
            !Settings::from_json(br#"{"pinch_zoom":false}"#)
                .unwrap()
                .pinch_zoom
        );
        let s = Settings {
            tabs: TabLayout::Right,
            tabs_collapsed: true,
            bars: BarSize::Roomy,
            appearance: Appearance::Dark,
            accent: Some(Swatch::Green),
            tint: Some(Swatch::Pink),
            translucent: true,
            web_inspector: true,
            share_passwords_with_agents: true,
            private_passwords: true,
            assistant_read: AssistantRead::Always,
            assistant_model: Some("gpt-6.2-sol".into()),
            assistant_thinking: Some("high".into()),
            assistant_provider: Some("openrouter".into()),
            assistant_choices: BTreeMap::from([(
                "anthropic".into(),
                AssistantChoice {
                    model: Some("claude-x".into()),
                    thinking: None,
                },
            )]),
            loop_guard: true,
            pinch_zoom: true,
            language: Some("tr".into()),
            source_wrap: false,
            typing_changes: true,
            journal_days: JournalAge::Never,
        };
        assert_eq!(Settings::from_json(&s.to_json()).unwrap(), s);
        assert!(
            Settings::default().source_wrap,
            "View Source wraps unless the file says otherwise"
        );
        assert!(
            !Settings::default().typing_changes,
            "what is typed stays as typed unless the file says otherwise"
        );
        for (file, age) in [
            (r#"{}"#, JournalAge::Days(30)),
            (r#"{"journal_days":45}"#, JournalAge::Days(45)),
            (r#"{"journal_days":"never"}"#, JournalAge::Never),
            // Not a time: never "at once".
            (r#"{"journal_days":0}"#, JournalAge::Days(30)),
        ] {
            let read = Settings::from_json(file.as_bytes()).unwrap();
            assert_eq!(read.journal_days, age, "{file}");
        }
        let text = String::from_utf8(s.to_json()).unwrap();
        assert!(
            text.contains("\"right\"") && text.contains("\"dark\"") && text.contains("\"green\""),
            "{text}"
        );
        // The bars are compact unless the file says roomy: a file of before the setting, and a value not known.
        assert_eq!(Settings::default().bars, BarSize::Compact);
        assert!(text.contains("\"bars\": \"roomy\""), "{text}");
        for file in [&br#"{"tabs":"left"}"#[..], &br#"{"bars":"huge"}"#[..]] {
            assert_eq!(Settings::from_json(file).unwrap().bars, BarSize::Compact);
        }
        assert_eq!(
            Settings::from_json(br#"{"bars":"roomy"}"#).unwrap().bars,
            BarSize::Roomy
        );
    }

    #[test]
    fn each_field_falls_back_alone() {
        assert_eq!(Settings::from_json(b"{}").unwrap(), Settings::default());
        // An unknown value costs only its own field: the others stay.
        let s = Settings::from_json(
            br#"{"tabs":"sideways","appearance":"dark","accent":"purple","later":1}"#,
        )
        .unwrap();
        assert_eq!(
            (s.tabs, s.appearance, s.accent),
            (TabLayout::Top, Appearance::Dark, None)
        );
        let s = Settings::from_json(br#"{"tabs":"left","tint":"orange"}"#).unwrap();
        assert_eq!((s.tabs, s.tint), (TabLayout::Left, Some(Swatch::Orange)));
        assert!(Settings::from_json(b"[1]").is_err());
        assert_eq!(parse::<Swatch>("graphite"), Some(Swatch::Graphite));
        // A color of the user's own: kept as `{"custom":"#rrggbb"}`, beside the fixed names.
        let own = Settings {
            accent: Some(Swatch::Custom(Rgb(0x33, 0x66, 0xcc))),
            tint: Some(Swatch::Pink),
            ..Settings::default()
        };
        let text = String::from_utf8(own.to_json()).unwrap();
        assert!(
            text.contains("\"#3366cc\"") && text.contains("\"pink\""),
            "{text}"
        );
        assert_eq!(Settings::from_json(text.as_bytes()).unwrap(), own);
        let s = Settings::from_json(br##"{"accent":{"custom":"blue"},"tint":"orange"}"##).unwrap();
        assert_eq!((s.accent, s.tint), (None, Some(Swatch::Orange)));
        assert_eq!(
            Swatch::named("#3366CC"),
            Some(Swatch::Custom(Rgb(0x33, 0x66, 0xcc)))
        );
        assert_eq!(
            Swatch::named("green").map(Swatch::name).as_deref(),
            Some("green")
        );
        assert_eq!(Swatch::Custom(Rgb(1, 2, 255)).name(), "#0102ff");
        assert_eq!(
            (Swatch::named("#12345"), Swatch::named("purple")),
            (None, None)
        );
        assert_eq!(parse::<Appearance>("sepia"), None);
    }

    #[test]
    fn load_survives_a_missing_or_bad_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        std::fs::write(dir.path().join(FILE), b"not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        let s = Settings {
            tabs: TabLayout::Left,
            ..Settings::default()
        };
        Settings::save_bytes(dir.path(), &s.to_json()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn each_provider_keeps_the_model_chosen_there() {
        let mut s = Settings::default();
        assert!(s.talk_to("chatgpt") && !s.talk_to("chatgpt"));
        (s.assistant_model, s.assistant_thinking) = (Some("gpt-a".into()), Some("high".into()));
        assert!(s.talk_to("anthropic"));
        assert_eq!((&s.assistant_model, &s.assistant_thinking), (&None, &None));
        s.assistant_model = Some("claude-b".into());
        assert_eq!(s.choice_at("chatgpt").model.as_deref(), Some("gpt-a"));
        assert_eq!(s.choice_at("anthropic").model.as_deref(), Some("claude-b"));
        assert_eq!(s.choice_at("google"), AssistantChoice::default());
        assert!(s.talk_to("chatgpt"));
        assert_eq!(s.assistant_model.as_deref(), Some("gpt-a"));
        assert_eq!(s.assistant_thinking.as_deref(), Some("high"));
        assert!(s.talk_to("anthropic"));
        assert_eq!(s.assistant_model.as_deref(), Some("claude-b"));
        assert_eq!(s.assistant_choices.len(), 1, "{:?}", s.assistant_choices);
    }
}

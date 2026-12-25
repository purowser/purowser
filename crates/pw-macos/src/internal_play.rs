//! `purowser://play`: the small game among the browser's own pages (a cat after the packets a lost connection
//! dropped; drawn by the page itself, no network). Kept here, in the profile: the best score and the look the
//! user picked, if they did (colour, or black and white; otherwise the game goes by the connection).

use serde_json::{Value, json};

const FILE: &str = "play.json";
/// More than a run can reach: what the page sends is only ever kept as a number in this range.
const MOST: u64 = 9_999_999;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Kept {
    best: u64,
    /// The look the user picked: black and white (`true`) or colour; `None`, never picked.
    mono: Option<bool>,
}

impl Kept {
    /// What a profile's file says; anything else in it (or no file) is a fresh start.
    fn from_json(bytes: &[u8]) -> Kept {
        let v: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        Kept {
            best: v["best"].as_u64().unwrap_or(0).min(MOST),
            mono: match v["look"].as_str() {
                Some("mono") => Some(true),
                Some("color") => Some(false),
                _ => None,
            },
        }
    }

    /// As kept in the file.
    fn to_json(self) -> Value {
        let look = self.mono.map(|m| if m { "mono" } else { "color" });
        json!({ "best": self.best, "look": look })
    }

    /// As the page is told: `mono` only for a look the user picked.
    fn answer(self) -> Value {
        match self.mono {
            Some(mono) => json!({ "best": self.best, "mono": mono }),
            None => json!({ "best": self.best }),
        }
    }

    /// With a finished run's score: the best only goes up.
    fn with_score(self, score: u64) -> Kept {
        Kept {
            best: self.best.max(score.min(MOST)),
            ..self
        }
    }
}

fn folder() -> Option<std::path::PathBuf> {
    crate::app::try_with_state(|s| s.profile.dir().to_path_buf())
}

fn read() -> Kept {
    folder()
        .and_then(|dir| std::fs::read(dir.join(FILE)).ok()) // io-ok: a few bytes, when the game's page opens or a run ends
        .map(|bytes| Kept::from_json(&bytes))
        .unwrap_or_default()
}

fn write(kept: Kept) {
    if let Some(dir) = folder() {
        let bytes = serde_json::to_vec(&kept.to_json()).unwrap_or_default();
        if let Err(e) = pw_core::session::write_atomic(&dir, FILE, &bytes) {
            crate::log::log(format!("play: not saved: {e}"));
        }
    }
}

pub fn strings() -> Value {
    use pw_i18n as l;
    json!({
        "lang": l::LANGUAGE_CODE(),
        "title": l::PLAY_PAGE_TITLE(),
        "picture": l::PLAY_PAGE_PICTURE(),
        "start": l::PLAY_PAGE_START(),
        "again": l::PLAY_PAGE_AGAIN(),
        "paused": l::PLAY_PAGE_PAUSED(),
        "keys": l::PLAY_PAGE_KEYS(),
        "best": l::PLAY_PAGE_BEST(),
        "color": l::PLAY_PAGE_COLOR(),
        "mono": l::PLAY_PAGE_MONO(),
        "offline": l::PLAY_PAGE_OFFLINE(),
        "online": l::PLAY_PAGE_ONLINE(),
        "open": l::PLAY_PAGE_OPEN(),
    })
}

pub fn post(route: &str, body: &Value) -> Option<Value> {
    match route {
        // What is kept; with a `score`, a finished run's.
        "best" => {
            let before = read();
            let after = match body["score"].as_u64() {
                Some(score) => before.with_score(score),
                None => before,
            };
            if after != before {
                write(after);
            }
            Some(after.answer())
        }
        "look" => {
            let before = read();
            let after = Kept {
                mono: body["mono"].as_bool().or(before.mono),
                ..before
            };
            if after != before {
                write(after);
            }
            Some(after.answer())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_only_goes_up_and_stays_in_range() {
        let kept = Kept::default().with_score(120);
        assert_eq!(kept.best, 120);
        assert_eq!(kept.with_score(80).best, 120);
        assert_eq!(kept.with_score(u64::MAX).best, MOST);
    }

    #[test]
    fn a_broken_file_is_a_fresh_start() {
        assert_eq!(Kept::from_json(b"not json"), Kept::default());
        assert_eq!(
            Kept::from_json(br#"{"best":"many","look":7}"#),
            Kept::default()
        );
        // A look never picked stays unpicked; the page isn't told one.
        assert_eq!(Kept::from_json(br#"{"best":3}"#).mono, None);
        assert_eq!(Kept::default().answer(), json!({ "best": 0 }));
        let kept = Kept::from_json(br#"{"best":42,"look":"mono"}"#);
        assert_eq!(
            kept,
            Kept {
                best: 42,
                mono: Some(true)
            }
        );
        assert_eq!(kept.answer(), json!({ "best": 42, "mono": true }));
        assert_eq!(Kept::from_json(kept.to_json().to_string().as_bytes()), kept);
    }
}

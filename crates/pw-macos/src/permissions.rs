//! Site permissions the user decided: camera, microphone and notifications, per origin. Asked once in the page's window;
//! the answer is kept in `<profile>/site-permissions.json` until the user resets it from the site panel.
//! Agents' tabs are never asked and never use a decision: their requests are declined.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const FILE: &str = "site-permissions.json";

/// An origin as the question names it: no scheme, and no port when it is the scheme's own
/// (`https://meet.example.com` → `meet.example.com`, `http://127.0.0.1:8080` → `127.0.0.1:8080`).
pub fn shown_site(origin: &str) -> String {
    let (scheme, rest) = origin.split_once("://").unwrap_or(("", origin));
    let rest = rest.trim_end_matches('/');
    let default_port = match scheme {
        "https" => Some(":443"),
        "http" => Some(":80"),
        _ => None,
    };
    match default_port.and_then(|p| rest.strip_suffix(p)) {
        Some(host) => host.to_string(),
        None => rest.to_string(),
    }
}

/// What a page asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capture {
    Camera,
    Microphone,
    Both,
    /// Showing notifications.
    Notifications,
}

impl Capture {
    fn devices(self) -> &'static [Device] {
        match self {
            Self::Camera => &[Device::Camera],
            Self::Microphone => &[Device::Microphone],
            Self::Both => &[Device::Camera, Device::Microphone],
            Self::Notifications => &[Device::Notifications],
        }
    }

    /// The question: "<site> wants to use your camera." / "<site> wants to show notifications."
    pub fn question(self, site: &str) -> String {
        match self {
            Self::Notifications => {
                pw_i18n::fill(pw_i18n::PERMISSION_ASK_NOTIFICATIONS(), &[("site", site)])
            }
            _ => pw_i18n::fill(
                pw_i18n::PERMISSION_ASK(),
                &[("site", site), ("device", self.label())],
            ),
        }
    }

    /// The card's title: "Show notifications?", "Use your camera?".
    pub fn title(self) -> &'static str {
        match self {
            Self::Camera => pw_i18n::PERMISSION_TITLE_CAMERA(),
            Self::Microphone => pw_i18n::PERMISSION_TITLE_MICROPHONE(),
            Self::Both => pw_i18n::PERMISSION_TITLE_CAMERA_AND_MICROPHONE(),
            Self::Notifications => pw_i18n::PERMISSION_TITLE_NOTIFICATIONS(),
        }
    }

    /// The card's symbol (SF Symbols).
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Camera | Self::Both => "video.fill",
            Self::Microphone => "mic.fill",
            Self::Notifications => "bell.badge.fill",
        }
    }

    /// For the question: "camera", "microphone", "camera and microphone".
    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => pw_i18n::PERMISSION_CAMERA(),
            Self::Microphone => pw_i18n::PERMISSION_MICROPHONE(),
            Self::Both => pw_i18n::PERMISSION_CAMERA_AND_MICROPHONE(),
            Self::Notifications => pw_i18n::PERMISSION_NOTIFICATIONS(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Camera,
    Microphone,
    Notifications,
}

impl Device {
    /// The device's name on its own (the site panel's rows).
    pub fn title(self) -> &'static str {
        match self {
            Self::Camera => pw_i18n::SITE_PANEL_CAMERA(),
            Self::Microphone => pw_i18n::SITE_PANEL_MICROPHONE(),
            Self::Notifications => pw_i18n::SITE_PANEL_NOTIFICATIONS(),
        }
    }

    /// Its SF Symbol.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Camera => "video.fill",
            Self::Microphone => "mic.fill",
            Self::Notifications => "bell.fill",
        }
    }
}

type Decisions = BTreeMap<String, BTreeMap<Device, bool>>;

static STORE: Mutex<Option<(PathBuf, Decisions)>> = Mutex::new(None);

pub fn open(profile: &Path) {
    let path = profile.join(FILE);
    let data = std::fs::read(&path) // io-ok: once at launch, a few hundred bytes
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, data));
}

fn with<T>(f: impl FnOnce(&mut PathBuf, &mut Decisions) -> T) -> Option<T> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(|(p, d)| f(p, d))
}

fn save(path: &Path, data: &Decisions) {
    let bytes = serde_json::to_vec_pretty(data).unwrap_or_default();
    if let Err(e) = pw_core::session::write_file(path, &bytes, true) {
        crate::log::log(format!("saving site permissions failed: {e}"));
    }
}

/// The user's decision for everything `capture` needs: `Some(true)` if all allowed, `Some(false)` if any blocked,
/// `None` while something is undecided.
pub fn decision(origin: &str, capture: Capture) -> Option<bool> {
    with(|_, d| {
        let site = d.get(origin)?;
        let mut all = true;
        for device in capture.devices() {
            match site.get(device) {
                Some(false) => return Some(false),
                Some(true) => {}
                None => all = false,
            }
        }
        all.then_some(true)
    })
    .flatten()
}

pub fn remember(origin: &str, capture: Capture, allowed: bool) {
    with(|path, d| {
        let site = d.entry(origin.to_owned()).or_default();
        for device in capture.devices() {
            site.insert(*device, allowed);
        }
        save(path, d);
    });
    if capture == Capture::Notifications {
        crate::notifications::policy_changed(origin, allowed);
    }
}

/// The decisions kept for `origin`, for the site panel.
pub fn of(origin: &str) -> Vec<(Device, bool)> {
    with(|_, d| {
        d.get(origin)
            .map(|s| s.iter().map(|(k, v)| (*k, *v)).collect())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

/// Forgets `origin`'s decisions: it asks again next time.
pub fn reset(origin: &str) {
    let had_notifications = with(|path, d| {
        let removed = d.remove(origin);
        if removed.is_some() {
            save(path, d);
        }
        removed.is_some_and(|s| s.contains_key(&Device::Notifications))
    })
    .unwrap_or(false);
    if had_notifications {
        crate::notifications::forget_policy(origin);
    }
}

/// The origins and their notification decisions (what WebKit's pages start with).
pub fn notification_decisions() -> Vec<(String, bool)> {
    with(|_, d| {
        d.iter()
            .filter_map(|(o, s)| s.get(&Device::Notifications).map(|a| (o.clone(), *a)))
            .collect()
    })
    .unwrap_or_default()
}

/// `scheme://host[:port]` of a URL, the key decisions are kept under.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // Drop any user info.
    let host = authority.rsplit('@').next()?;
    (!host.is_empty()).then(|| {
        format!(
            "{}://{}",
            scheme.to_ascii_lowercase(),
            host.to_ascii_lowercase()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_name_the_site_without_its_scheme() {
        assert_eq!(shown_site("https://meet.example.com"), "meet.example.com");
        assert_eq!(
            shown_site("https://meet.example.com:443"),
            "meet.example.com"
        );
        assert_eq!(shown_site("http://127.0.0.1:58982"), "127.0.0.1:58982");
        assert_eq!(shown_site("http://localhost:80/"), "localhost");
        assert_eq!(shown_site("https://a.test:8443"), "a.test:8443");
    }

    #[test]
    fn origins() {
        assert_eq!(
            origin_of("https://Meet.Example.com/a?b").as_deref(),
            Some("https://meet.example.com")
        );
        assert_eq!(
            origin_of("http://127.0.0.1:8080/x").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(origin_of("about:blank"), None);
    }
}

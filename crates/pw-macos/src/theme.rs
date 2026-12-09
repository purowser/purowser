//! The theme: Light / Dark / System, an accent color, and a tint for the window's frame.
//!
//! - The appearance is set on the app (`NSApp.appearance`): the chrome, menus, panels and the user's pages follow.
//!   Agents' web views are pinned to the system's appearance while it is overridden, so an agent's page renders the
//!   same whatever the user picks. The system's appearance is read from the `AppleInterfaceStyle` user default (the
//!   app's effective appearance reports the override) and followed through `AppleInterfaceThemeChangedNotification`.
//! - Every accent the chrome draws comes from `accent()`; AppKit's own (text selection, standard controls, menu
//!   highlight) keep the system's.
//! - Nothing happens in the headless host: no user windows, and its pages are agents'.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor,
};
use objc2_foundation::{MainThreadMarker, NSString};
use pw_core::settings::{Appearance, Settings, Swatch};

thread_local! {
    /// The theme in force (set by `apply`), read on every draw: never from the app state, which may be borrowed.
    static CURRENT: Cell<(Appearance, Option<Swatch>, Option<Swatch>)> = const { Cell::new((Appearance::System, None, None)) };
    /// Watches the system's appearance while the app's is overridden (made once, when first needed).
    static WATCH: RefCell<Option<Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>>> =
        const { RefCell::new(None) };
}

thread_local! {
    /// Whether windows' frames show what is behind them; set by `apply`.
    static TRANSLUCENT: Cell<bool> = const { Cell::new(false) };
}

/// Whether a window's frame shows what is behind it (the user's setting): else it has a color of its own.
pub fn translucent() -> bool {
    TRANSLUCENT.with(|t| t.get())
}

/// The frame's own color when it isn't translucent: fixed, one for light and one for dark. Not the system's window
/// background, which the system may tint from the desktop picture.
pub fn frame_color(dark: bool) -> Retained<NSColor> {
    let v = if dark { 0.165 } else { 0.925 };
    NSColor::colorWithSRGBRed_green_blue_alpha(v, v, v, 1.0)
}

/// The tint's opacity over the window's frame (10 % reads in light and dark).
const TINT_ALPHA: f64 = 0.10;

pub fn color(s: Swatch) -> Retained<NSColor> {
    match s {
        Swatch::Blue => NSColor::systemBlueColor(),
        Swatch::Green => NSColor::systemGreenColor(),
        Swatch::Orange => NSColor::systemOrangeColor(),
        Swatch::Pink => NSColor::systemPinkColor(),
        Swatch::Graphite => NSColor::systemGrayColor(),
        Swatch::Custom(pw_core::settings::Rgb(r, g, b)) => {
            let part = |v: u8| f64::from(v) / 255.0;
            NSColor::colorWithSRGBRed_green_blue_alpha(part(r), part(g), part(b), 1.0)
        }
    }
}

/// `color` as sRGB bytes; `None` when it has no place in sRGB (a pattern color).
pub fn rgb_of(color: &NSColor) -> Option<pw_core::settings::Rgb> {
    // Converted first: asking a gray or a catalog color for its red raises.
    let color = color.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())?;
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(pw_core::settings::Rgb(
        byte(color.redComponent()),
        byte(color.greenComponent()),
        byte(color.blueComponent()),
    ))
}

/// The accent color the chrome draws with (focus rings, the loading ring, progress, links, selections).
pub fn accent() -> Retained<NSColor> {
    match CURRENT.with(|c| c.get()).1 {
        Some(s) => color(s),
        None => NSColor::controlAccentColor(),
    }
}

/// The accent as a CSS color (`#rrggbb`), for the browser's own pages; `None` when it can't be put in sRGB.
pub fn accent_css() -> Option<String> {
    let color = accent().colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())?;
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        byte(color.redComponent()),
        byte(color.greenComponent()),
        byte(color.blueComponent())
    ))
}

/// The frame's tint, if one is chosen (already at its opacity).
pub fn tint() -> Option<Retained<NSColor>> {
    CURRENT
        .with(|c| c.get())
        .2
        .map(|s| color(s).colorWithAlphaComponent(TINT_ALPHA))
}

/// The theme in force (test hooks).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn current() -> (Appearance, Option<Swatch>, Option<Swatch>) {
    CURRENT.with(|c| c.get())
}

/// Whether the system (not the app) is in Dark.
fn system_dark() -> bool {
    objc2_foundation::NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str("AppleInterfaceStyle"))
        .is_some_and(|s| s.to_string() == "Dark")
}

fn named(dark: bool) -> Option<Retained<NSAppearance>> {
    unsafe {
        NSAppearance::appearanceNamed(if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        })
    }
}

/// The appearance an agent's web view gets: the system's while the app's is overridden, else none (it inherits).
pub fn agent_appearance() -> Option<Retained<NSAppearance>> {
    match CURRENT.with(|c| c.get()).0 {
        Appearance::System => None,
        _ => named(system_dark()),
    }
}

/// The appearance the user's pages render with: the one chosen in Settings, the system's for System. A private
/// window's chrome is always dark; its pages keep this.
pub fn page_appearance() -> Option<Retained<NSAppearance>> {
    named(match CURRENT.with(|c| c.get()).0 {
        Appearance::System => system_dark(),
        Appearance::Light => false,
        Appearance::Dark => true,
    })
}

/// The fixed frame color of a private window, whatever the theme.
pub fn private_frame() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.16, 0.13, 0.22, 1.0)
}

/// Puts the settings' theme in force: the app's appearance, agents' pins, every window's tint and colors.
pub fn apply(mtm: MainThreadMarker, s: &Settings) {
    if crate::app::headless() {
        return;
    }
    let next = (s.appearance, s.accent, s.tint);
    let before = CURRENT.with(|c| c.replace(next));
    TRANSLUCENT.with(|t| t.set(s.translucent));
    if before.0 != next.0 || before == next {
        let app = NSApplication::sharedApplication(mtm);
        app.setAppearance(
            match next.0 {
                Appearance::System => None,
                Appearance::Light => named(false),
                Appearance::Dark => named(true),
            }
            .as_deref(),
        );
    }
    if next.0 != Appearance::System {
        watch_system();
    }
    let windows = crate::app::with_state(|st| st.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(mut w) = w.try_borrow_mut() {
            w.apply_theme();
        }
    }
}

/// Follows a switch of the system's appearance: agents' pins move with it.
pub fn watch_system() {
    WATCH.with(|w| {
        if w.borrow().is_some() {
            return;
        }
        let block =
            block2::RcBlock::new(|_n: std::ptr::NonNull<objc2_foundation::NSNotification>| {
                crate::window::defer(|| {
                    let windows =
                        crate::app::with_state(|st| st.windows.clone()).unwrap_or_default();
                    for w in windows {
                        if let Ok(w) = w.try_borrow() {
                            w.pin_agent_pages();
                        }
                    }
                });
            });
        let center = objc2_foundation::NSDistributedNotificationCenter::defaultCenter();
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(&NSString::from_str(
                    "AppleInterfaceThemeChangedNotification",
                )),
                None,
                Some(&objc2_foundation::NSOperationQueue::mainQueue()),
                &block,
            )
        };
        *w.borrow_mut() = Some(token);
    });
}

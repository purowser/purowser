//! The downloads button's own signs. While the user's downloads run: a ring around the arrow fills with their
//! progress (an arc turns while a size is unknown), and the arrow drops in once when one starts. When the last one
//! ends: the ring closes and fades, and the button keeps the accent color (red when it failed) until the panel is
//! opened. Built with the first download. Core Animation runs the motion, which only the user's own downloads cause
//! and which Reduce Motion and background mode turn off; nothing repeats while nothing downloads.

use std::cell::Cell;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSButton, NSColor};
use objc2_foundation::NSString;

use crate::downloads::{Ended, Summary};
use crate::ui;

/// The ring's radius and width, inside the 28 pt button.
const RADIUS: f64 = 9.5;
const LINE: f64 = 2.0;

pub struct Badge {
    track: Retained<AnyObject>,
    ring: Retained<AnyObject>,
    shown: Cell<Option<Summary>>,
    spinning: Cell<bool>,
}

impl Badge {
    pub fn new(button: &NSButton) -> Option<Self> {
        button.setWantsLayer(true);
        let layer: Option<Retained<AnyObject>> = unsafe { msg_send![button, layer] };
        let layer = layer?;
        let bounds = button.bounds();
        let track = ui::ring_layer(bounds, RADIUS, LINE)?;
        let ring = ui::ring_layer(bounds, RADIUS, LINE)?;
        unsafe {
            for l in [&track, &ring] {
                let _: () = msg_send![&**l, setHidden: true];
                let _: () = msg_send![&*layer, addSublayer: &**l];
            }
            let _: () = msg_send![&*ring, setStrokeEnd: 0.0f64];
        }
        Some(Self {
            track,
            ring,
            shown: Cell::new(None),
            spinning: Cell::new(false),
        })
    }

    /// Draws everything again on the next update (the theme changed).
    pub fn reset(&self) {
        self.shown.set(None);
    }

    /// The last summary shown (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn shown(&self) -> Option<Summary> {
        self.shown.get()
    }

    pub fn update(&self, button: &NSButton, s: Summary) {
        let before = self.shown.replace(Some(s));
        if before == Some(s) {
            return;
        }
        let motion = ui::motion_allowed();
        let was_active = before.map_or(0, |b| b.active);
        // Only progress moved: the ring alone (this runs four times a second while something downloads).
        let face_changed = before.is_none_or(|b| b.active != s.active || b.unseen != s.unseen);
        if face_changed {
            unsafe {
                let accent = crate::theme::accent().CGColor();
                let track = NSColor::labelColor()
                    .colorWithAlphaComponent(0.16)
                    .CGColor();
                let _: () = msg_send![&*self.ring, setStrokeColor: &*accent];
                let _: () = msg_send![&*self.track, setStrokeColor: &*track];
            }
        }
        if s.active > 0 {
            if face_changed {
                let label = pw_i18n::fill(
                    pw_i18n::DOWNLOADS_ACTIVE(),
                    &[("count", &s.active.to_string())],
                );
                ui::set_button_symbol(button, "arrow.down", &label);
            }
            unsafe {
                let _: () =
                    msg_send![&*self.ring, removeAnimationForKey: &*NSString::from_str("fade")];
                let _: () = msg_send![&*self.ring, setOpacity: 1.0f32];
                let _: () = msg_send![&*self.track, setHidden: false];
                let _: () = msg_send![&*self.ring, setHidden: false];
            }
            match s.fraction {
                Some(f) => {
                    self.spin(false);
                    unsafe { msg_send![&*self.ring, setStrokeEnd: f] }
                }
                None => {
                    unsafe { msg_send![&*self.ring, setStrokeEnd: 0.28f64] }
                    self.spin(motion);
                }
            }
            if s.active > was_active && motion {
                ui::drop_in(button);
            }
            return;
        }
        self.spin(false);
        unsafe {
            let _: () = msg_send![&*self.track, setHidden: true];
        }
        // The last one just ended well: the ring closes and fades.
        if was_active > 0 && s.unseen == Some(Ended::Done) && motion {
            unsafe {
                let _: () = msg_send![&*self.ring, setStrokeEnd: 1.0f64];
            }
            ui::fade_out(&self.ring, 0.7);
        } else {
            unsafe {
                let _: () = msg_send![&*self.ring, setHidden: true];
            }
        }
        // A white arrow on a colored disc (the bezel ignores a tint, so the image carries the color).
        let white = NSColor::whiteColor();
        match s.unseen {
            Some(Ended::Done) => ui::set_button_symbol_colored(
                button,
                "arrow.down.circle.fill",
                pw_i18n::DOWNLOADS_FINISHED(),
                Some(&[&white, &crate::theme::accent()]),
            ),
            // Its own glyph: with an orange accent the discs alone would be close.
            Some(Ended::Failed) => ui::set_button_symbol_colored(
                button,
                "exclamationmark.circle.fill",
                pw_i18n::DOWNLOADS_FAILED(),
                Some(&[&white, &NSColor::systemRedColor()]),
            ),
            None => ui::set_button_symbol(button, "arrow.down.circle", pw_i18n::DOWNLOADS_DONE()),
        }
    }

    /// The arc turns while a size is unknown (never with Reduce Motion: it stays still).
    fn spin(&self, on: bool) {
        if self.spinning.replace(on) == on {
            return;
        }
        if on {
            ui::spin_forever(&self.ring, 1.0);
        } else {
            unsafe {
                let _: () =
                    msg_send![&*self.ring, removeAnimationForKey: &*NSString::from_str("spin")];
            }
        }
    }
}

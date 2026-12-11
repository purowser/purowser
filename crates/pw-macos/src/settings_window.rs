//! The settings window: the theme (appearance, accent, tint) and the tab layout. Purowser →
//! Settings… (⌘,). Built when it first opens, then kept and reused: macOS keeps a closed window's ~4 MB of surfaces
//! anyway, and a new window per opening grew the app (35 → 39 MB on the first opening, not returned on close; up to
//! 43 MB after 20 openings with a new window each time). It is not a browser window (no tabs, not in the session).
//! Its controls follow the settings through `refresh`, which every change calls, the View menu's too.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibilityRadioButtonRole, NSBackingStoreType, NSButton, NSColor, NSFont,
    NSSegmentSwitchTracking, NSSegmentedControl, NSTextField, NSWindow, NSWindowDelegate,
    NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSString};
use pw_core::settings::{Appearance, Swatch, TabLayout};

use crate::ui::{self, Mouse, PwView, Target};

const WIDTH: f64 = 506.0;
const LABEL_X: f64 = 28.0;
const CONTROL_X: f64 = 168.0;
const CONTROL_W: f64 = WIDTH - CONTROL_X - 28.0;
const SWATCH: f64 = 26.0;
const SWATCH_STEP: f64 = 48.0;

struct Open {
    window: Retained<NSWindow>,
    _delegate: Retained<Delegate>,
    appearance: Retained<NSSegmentedControl>,
    tabs: Retained<NSSegmentedControl>,
    collapse: Retained<NSButton>,
    language: Retained<objc2_app_kit::NSPopUpButton>,
    share_passwords: Retained<NSButton>,
    private_passwords: Retained<NSButton>,
    loop_guard: Retained<NSButton>,
    pinch_zoom: Retained<NSButton>,
    translucent: Retained<NSButton>,
    accents: Vec<(Option<Swatch>, Retained<PwView>)>,
    tints: Vec<(Option<Swatch>, Retained<PwView>)>,
    /// A color of the user's own, for the accent and for the tint: each opens the system's colors panel.
    accent_own: Retained<PwView>,
    tint_own: Retained<PwView>,
    _targets: Vec<Retained<Target>>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWSettingsWindowDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _n: &NSNotification) {
            // Kept for the next opening (see the module docs). The colors panel a well opened goes with the window:
            // later, not from inside this callback.
            let mtm = self.mtm();
            crate::window::defer(move || {
                if objc2_app_kit::NSColorPanel::sharedColorPanelExists(mtm) {
                    let panel = objc2_app_kit::NSColorPanel::sharedColorPanel(mtm);
                    unsafe { panel.setTarget(None) };
                    panel.close();
                }
            });
        }
    }

    impl Delegate {
        /// ⌘W (Close Tab) closes this window.
        #[unsafe(method(closeTab:))]
        fn close_tab(&self, _sender: Option<&NSObject>) {
            close();
        }

        /// ⌘T and ⌘L act on the frontmost browser window.
        #[unsafe(method(newTab:))]
        fn new_tab(&self, _sender: Option<&NSObject>) {
            crate::app::in_front_window(|w| {
                w.open_tab(pw_core::tabs::Owner::Human, None, true);
            });
        }

        #[unsafe(method(openLocation:))]
        fn open_location(&self, _sender: Option<&NSObject>) {
            crate::app::in_front_window(|w| w.focus_address());
        }
    }
);

/// Opens the window (builds it on first use), or brings it front.
pub fn show(mtm: MainThreadMarker) {
    if crate::app::headless() {
        return;
    }
    let built = OPEN.with(|o| o.borrow().is_some());
    if !built {
        let open = build(mtm);
        open.window.center();
        OPEN.with(|o| *o.borrow_mut() = Some(open));
        refresh();
    }
    OPEN.with(|o| {
        if let Some(open) = o.borrow().as_ref() {
            open.window.makeKeyAndOrderFront(None);
        }
    });
}

pub fn close() {
    let window = OPEN.with(|o| o.borrow().as_ref().map(|o| o.window.clone()));
    if let Some(w) = window {
        w.close();
    }
}

/// The controls follow the settings (the window, the View menu, the test hooks change them).
pub fn refresh() {
    let Some(s) = crate::app::try_with_state(|s| s.settings.clone()) else {
        return;
    };
    OPEN.with(|o| {
        let o = o.borrow();
        let Some(open) = o.as_ref() else { return };
        open.appearance.setSelectedSegment(match s.appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        });
        open.tabs.setSelectedSegment(match s.tabs {
            TabLayout::Top => 0,
            TabLayout::Left => 1,
            TabLayout::Right => 2,
        });
        open.collapse.setState(if s.tabs_collapsed { 1 } else { 0 });
        open.collapse.setEnabled(s.tabs != TabLayout::Top);
        let at = s.language.as_deref().and_then(|code| {
            pw_i18n::LANGUAGES
                .iter()
                .position(|(c, _)| *c == code)
                .map(|i| i + 1)
        });
        open.language.selectItemAtIndex(at.unwrap_or(0) as isize);
        open.share_passwords
            .setState(if s.share_passwords_with_agents { 1 } else { 0 });
        open.private_passwords
            .setState(if s.private_passwords { 1 } else { 0 });
        open.translucent.setState(if s.translucent { 1 } else { 0 });
        open.loop_guard.setState(if s.loop_guard { 1 } else { 0 });
        open.pinch_zoom.setState(if s.pinch_zoom { 1 } else { 0 });
        // The rings: each swatch reads the theme in force when it draws.
        for (_, view) in open.accents.iter().chain(open.tints.iter()) {
            view.setNeedsDisplay(true);
        }
        open.accent_own.setNeedsDisplay(true);
        open.tint_own.setNeedsDisplay(true);
    });
}

fn label(mtm: MainThreadMarker, text: &str, y: f64) -> Retained<NSTextField> {
    let l = ui::label(mtm, text, 13.0);
    l.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        objc2_app_kit::NSFontWeightMedium
    })));
    l.setFrame(ui::rect(LABEL_X, y, CONTROL_X - LABEL_X - 12.0, 18.0));
    l
}

fn segmented(
    mtm: MainThreadMarker,
    labels: &[&str],
    targets: &mut Vec<Retained<Target>>,
    pick: impl Fn(isize) + 'static,
) -> Retained<NSSegmentedControl> {
    let cell: std::rc::Rc<RefCell<Option<Retained<NSSegmentedControl>>>> = Default::default();
    let read = cell.clone();
    let target = Target::new(mtm, move || {
        if let Some(c) = read.borrow().as_ref() {
            pick(c.selectedSegment());
        }
    });
    let names: Vec<Retained<NSString>> = labels.iter().map(|l| NSString::from_str(l)).collect();
    let control = unsafe {
        NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
            &NSArray::from_retained_slice(&names),
            NSSegmentSwitchTracking::SelectOne,
            Some(&target),
            Some(Target::selector()),
            mtm,
        )
    };
    *cell.borrow_mut() = Some(control.clone());
    targets.push(target);
    control
}

/// The user's own color in force for a row (the accent's, or the tint's), if that is what is in force.
fn own_color(tint: bool) -> Option<Swatch> {
    let (_, accent, current_tint) = crate::theme::current();
    let value = if tint { current_tint } else { accent };
    value.filter(|v| matches!(v, Swatch::Custom(_)))
}

/// A pick in the colors panel, for a row.
fn pick_own(mtm: MainThreadMarker, tint: bool, rgb: pw_core::settings::Rgb) {
    let own = Some(Some(Swatch::Custom(rgb)));
    if tint {
        crate::app::set_theme(mtm, None, None, own);
    } else {
        crate::app::set_theme(mtm, None, own, None);
    }
}

/// The swatch for a color of the user's own: a disc in the spectrum's colors (it opens the colors panel). While
/// such a color is in force it has the ring the chosen swatch has, and that color in its middle.
fn paint_own(bounds: objc2_foundation::NSRect, chosen: Option<Swatch>) {
    use objc2_app_kit::NSBezierPath;
    use objc2_foundation::NSPoint;
    let center = NSPoint::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let radius = bounds.size.width.min(bounds.size.height) / 2.0;
    let wedges = 72;
    let step = 360.0 / wedges as f64;
    for i in 0..wedges {
        let path = NSBezierPath::bezierPath();
        path.moveToPoint(center);
        // A little past its end: no seams between wedges.
        path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
            center,
            radius - 0.5,
            i as f64 * step,
            (i + 1) as f64 * step + 0.6,
            false,
        );
        path.closePath();
        NSColor::colorWithHue_saturation_brightness_alpha(i as f64 / wedges as f64, 0.78, 1.0, 1.0)
            .setFill();
        path.fill();
    }
    let disc = |r: f64| {
        NSBezierPath::bezierPathWithOvalInRect(ui::rect(
            center.x - r,
            center.y - r,
            2.0 * r,
            2.0 * r,
        ))
    };
    match chosen {
        Some(own) => {
            let ring = disc(radius - 1.25);
            ring.setLineWidth(2.5);
            NSColor::labelColor().setStroke();
            ring.stroke();
            let middle = disc(radius - 6.5);
            crate::theme::color(own).setFill();
            middle.fill();
            middle.setLineWidth(1.5);
            NSColor::whiteColor().setStroke();
            middle.stroke();
        }
        None => {
            let edge = disc(radius - 0.25);
            edge.setLineWidth(0.5);
            ui::colors::border().setStroke();
            edge.stroke();
        }
    }
}

/// A round swatch with its name under it; a ring marks the chosen one. `None` is "System" (accent) or "None" (tint).
fn swatch(
    mtm: MainThreadMarker,
    parent: &PwView,
    (x, y): (f64, f64),
    value: Option<Swatch>,
    name: &str,
    tint: bool,
    pick: impl Fn() + Clone + 'static,
) -> Retained<PwView> {
    let view = PwView::new(mtm);
    view.setFrame(ui::rect(x, y, SWATCH, SWATCH));
    view.on_layer(move |_, l| {
        let chosen = {
            let (_, accent, current_tint) = crate::theme::current();
            if tint {
                current_tint == value
            } else {
                accent == value
            }
        };
        let fill = match value {
            Some(s) => crate::theme::color(s),
            None if tint => NSColor::windowBackgroundColor(),
            None => NSColor::controlAccentColor(),
        };
        let ring = if chosen {
            (NSColor::labelColor(), 2.5)
        } else {
            (ui::colors::border(), 0.5)
        };
        ui::style_layer(l, Some(&fill), Some((&ring.0, ring.1)), SWATCH / 2.0);
    });
    if value.is_none() && tint {
        // "None": a slash across the plain circle.
        let slash = ui::image_view(mtm, ui::symbol("line.diagonal", name).as_deref());
        slash.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        slash.setFrame(ui::rect(5.0, 5.0, SWATCH - 10.0, SWATCH - 10.0));
        view.addSubview(&slash);
    }
    view.set_accessibility(unsafe { NSAccessibilityRadioButtonRole }, name);
    let p = pick.clone();
    view.on_mouse(move |_, m| {
        if let Mouse::Down { .. } = m {
            p();
        }
    });
    view.on_press(pick);
    parent.addSubview(&view);
    let caption = ui::label(mtm, name, 10.5);
    caption.setTextColor(Some(&NSColor::secondaryLabelColor()));
    caption.setAlignment(objc2_app_kit::NSTextAlignment::Center);
    // Wider than the step: a long name ("Graphite") may reach under its neighbors' gaps.
    caption.setFrame(ui::rect(
        x + SWATCH / 2.0 - 30.0,
        y + SWATCH + 3.0,
        60.0,
        14.0,
    ));
    parent.addSubview(&caption);
    view
}

fn build(mtm: MainThreadMarker) -> Open {
    let height = 726.0;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, height),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(pw_i18n::SETTINGS_TITLE()));
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    window.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*delegate)));

    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, height));
    let mut targets = Vec::new();

    let set_theme = move |appearance: Option<Appearance>,
                          accent: Option<Option<Swatch>>,
                          tint: Option<Option<Swatch>>| {
        crate::app::set_theme(mtm, appearance, accent, tint);
    };

    // Appearance.
    let mut y = 26.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_APPEARANCE(), y + 3.0));
    let appearance = segmented(
        mtm,
        &[
            pw_i18n::SETTINGS_APPEARANCE_SYSTEM(),
            pw_i18n::SETTINGS_APPEARANCE_LIGHT(),
            pw_i18n::SETTINGS_APPEARANCE_DARK(),
        ],
        &mut targets,
        move |i| {
            let a = match i {
                1 => Appearance::Light,
                2 => Appearance::Dark,
                _ => Appearance::System,
            };
            crate::app::set_theme(mtm, Some(a), None, None);
        },
    );
    appearance.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 24.0));
    root.addSubview(&appearance);

    // Accent and tint swatches.
    let names = |s: Option<Swatch>, tint: bool| match s {
        None if tint => pw_i18n::SETTINGS_SWATCH_NONE(),
        None => pw_i18n::SETTINGS_SWATCH_SYSTEM(),
        Some(Swatch::Blue) => pw_i18n::SETTINGS_SWATCH_BLUE(),
        Some(Swatch::Green) => pw_i18n::SETTINGS_SWATCH_GREEN(),
        Some(Swatch::Orange) => pw_i18n::SETTINGS_SWATCH_ORANGE(),
        Some(Swatch::Pink) => pw_i18n::SETTINGS_SWATCH_PINK(),
        Some(Swatch::Graphite) => pw_i18n::SETTINGS_SWATCH_GRAPHITE(),
        Some(Swatch::Custom(_)) => pw_i18n::SETTINGS_SWATCH_CUSTOM(),
    };
    let values: Vec<Option<Swatch>> = std::iter::once(None).chain(Swatch::ALL.map(Some)).collect();
    let mut rows = Vec::new();
    let mut wells = Vec::new();
    for (tint, title) in [
        (false, pw_i18n::SETTINGS_ACCENT()),
        (true, pw_i18n::SETTINGS_TINT()),
    ] {
        y += 58.0;
        root.addSubview(&label(mtm, title, y + 4.0));
        let mut views = Vec::new();
        for (i, v) in values.iter().enumerate() {
            let v = *v;
            let pick = move || {
                if tint {
                    set_theme(None, None, Some(v));
                } else {
                    set_theme(None, Some(v), None);
                }
            };
            let view = swatch(
                mtm,
                &root,
                (CONTROL_X + 4.0 + i as f64 * SWATCH_STEP, y),
                v,
                names(v, tint),
                tint,
                pick,
            );
            views.push((v, view));
        }
        rows.push(views);
        // After the fixed ones: a round swatch in the spectrum's colors, which opens the system's colors panel.
        let x = CONTROL_X + 4.0 + values.len() as f64 * SWATCH_STEP;
        let own = PwView::new(mtm);
        own.setFrame(ui::rect(x, y, SWATCH, SWATCH));
        own.on_paint(move |v, _| paint_own(v.bounds(), own_color(tint)));
        own.set_accessibility(
            unsafe { NSAccessibilityRadioButtonRole },
            pw_i18n::SETTINGS_SWATCH_CUSTOM(),
        );
        // The panel's picks come here while this row's swatch was the one pressed last.
        let target = Target::new(mtm, move || {
            let panel = objc2_app_kit::NSColorPanel::sharedColorPanel(mtm);
            if let Some(rgb) = crate::theme::rgb_of(&panel.color()) {
                pick_own(mtm, tint, rgb);
            }
        });
        let panel_target = target.clone();
        let open_panel = move || {
            let panel = objc2_app_kit::NSColorPanel::sharedColorPanel(mtm);
            unsafe {
                // Not this row's yet: the color set next must not come back as a pick.
                panel.setTarget(None);
            }
            if let Some(own) = own_color(tint) {
                panel.setColor(&crate::theme::color(own));
            }
            unsafe {
                panel.setTarget(Some(&panel_target));
                panel.setAction(Some(Target::selector()));
            }
            panel.makeKeyAndOrderFront(None);
        };
        let press = open_panel.clone();
        own.on_mouse(move |_, m| {
            if let Mouse::Down { .. } = m {
                press();
            }
        });
        own.on_press(open_panel);
        targets.push(target);
        root.addSubview(&own);
        let caption = ui::label(mtm, pw_i18n::SETTINGS_SWATCH_CUSTOM(), 10.5);
        caption.setTextColor(Some(&NSColor::secondaryLabelColor()));
        caption.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        caption.setFrame(ui::rect(
            x + SWATCH / 2.0 - 30.0,
            y + SWATCH + 3.0,
            60.0,
            14.0,
        ));
        root.addSubview(&caption);
        wells.push(own);
    }
    let tints = rows.pop().unwrap_or_default();
    let accents = rows.pop().unwrap_or_default();
    let tint_own = wells.pop().expect("the tint's own swatch");
    let accent_own = wells.pop().expect("the accent's own swatch");

    // Whether the frame shows what is behind the window.
    y += 50.0;
    let translucent_target = Target::new(mtm, move || {
        let on = crate::app::try_with_state(|s| s.settings.translucent).unwrap_or(false);
        crate::app::set_translucent(mtm, !on);
    });
    let translucent = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_TRANSLUCENT()),
            Some(&translucent_target),
            Some(Target::selector()),
            mtm,
        )
    };
    translucent.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&translucent);
    targets.push(translucent_target);

    // Tabs.
    y += 44.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_TABS(), y + 3.0));
    let tabs = segmented(
        mtm,
        &[
            pw_i18n::SETTINGS_TABS_TOP(),
            pw_i18n::SETTINGS_TABS_LEFT(),
            pw_i18n::SETTINGS_TABS_RIGHT(),
        ],
        &mut targets,
        |i| {
            let layout = match i {
                1 => TabLayout::Left,
                2 => TabLayout::Right,
                _ => TabLayout::Top,
            };
            crate::app::set_tab_layout(layout, crate::app::tab_layout().1);
        },
    );
    tabs.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 24.0));
    root.addSubview(&tabs);
    y += 34.0;
    let collapse_target = Target::new(mtm, || {
        let (layout, rail) = crate::app::tab_layout();
        crate::app::set_tab_layout(layout, !rail);
    });
    let collapse = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_TABS_COLLAPSE()),
            Some(&collapse_target),
            Some(Target::selector()),
            mtm,
        )
    };
    collapse.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&collapse);
    targets.push(collapse_target);

    // Language: the Mac's (named after the pack it picks), then each pack by its own name. In force when Purowser
    // opens again: the menus and windows are built in it.
    y += 44.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_LANGUAGE(), y + 3.0));
    let language = objc2_app_kit::NSPopUpButton::new(mtm);
    let system_name = pw_i18n::LANGUAGES
        .iter()
        .find(|(code, _)| *code == crate::app::system_language())
        .map_or("", |(_, name)| *name);
    language.addItemWithTitle(&NSString::from_str(&pw_i18n::fill(
        pw_i18n::SETTINGS_LANGUAGE_SYSTEM(),
        &[("language", system_name)],
    )));
    for (_, name) in pw_i18n::LANGUAGES {
        language.addItemWithTitle(&NSString::from_str(name));
    }
    let picked = language.clone();
    let language_target = Target::new(mtm, move || {
        let i = picked.indexOfSelectedItem();
        let choice = (i > 0)
            .then(|| pw_i18n::LANGUAGES.get(i as usize - 1))
            .flatten()
            .map(|(code, _)| code.to_string());
        crate::app::set_language(choice);
    });
    unsafe {
        language.setTarget(Some(&language_target));
        language.setAction(Some(Target::selector()));
    }
    // Its box starts where the other controls' do, and its text sits level with the row's label (measured).
    language.setFrame(ui::rect(CONTROL_X, y - 2.0, 200.0, 26.0));
    root.addSubview(&language);
    targets.push(language_target);
    let language_hint = ui::label(mtm, pw_i18n::SETTINGS_LANGUAGE_HINT(), 11.0);
    language_hint.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    language_hint.setFrame(ui::rect(CONTROL_X, y + 28.0, CONTROL_W, 16.0));
    root.addSubview(&language_hint);
    y += 18.0;

    // Passwords: the window, and whether agents may sign in with them.
    y += 48.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_PASSWORDS(), y + 3.0));
    let open_target = Target::new(mtm, move || crate::passwords_window::show(mtm));
    let open_passwords = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::MENU_APP_PASSWORDS()),
            Some(&open_target),
            Some(Target::selector()),
            mtm,
        )
    };
    open_passwords.setFrame(ui::rect(CONTROL_X - 6.0, y - 2.0, 130.0, 28.0));
    root.addSubview(&open_passwords);
    targets.push(open_target);
    y += 36.0;
    let share_target = Target::new(mtm, || {
        crate::app::set_share_passwords(!crate::passwords::shared_setting());
    });
    let share_passwords = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_SHARE_PASSWORDS()),
            Some(&share_target),
            Some(Target::selector()),
            mtm,
        )
    };
    share_passwords.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&share_passwords);
    targets.push(share_target);
    let hint = ui::label(mtm, pw_i18n::SETTINGS_SHARE_PASSWORDS_HINT(), 11.0);
    hint.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    hint.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    hint.setFrame(ui::rect(CONTROL_X + 20.0, y + 22.0, CONTROL_W - 20.0, 30.0));
    root.addSubview(&hint);
    y += 60.0;
    let private_target = Target::new(mtm, || {
        crate::app::set_private_passwords(!crate::app::private_passwords());
    });
    let private_passwords = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_PRIVATE_PASSWORDS()),
            Some(&private_target),
            Some(Target::selector()),
            mtm,
        )
    };
    private_passwords.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&private_passwords);
    targets.push(private_target);

    // Agents: what Purowser does when an agent asks (D-42).
    y += 36.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_AGENTS(), y + 3.0));
    let approvals_target = Target::new(mtm, move || crate::approvals_window::show(mtm));
    let approvals = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_AGENT_APPROVALS()),
            Some(&approvals_target),
            Some(Target::selector()),
            mtm,
        )
    };
    approvals.setFrame(ui::rect(CONTROL_X - 6.0, y - 2.0, 170.0, 28.0));
    root.addSubview(&approvals);
    targets.push(approvals_target);

    // Experiments: the loop guard.
    y += 48.0;
    root.addSubview(&label(mtm, pw_i18n::SETTINGS_EXPERIMENTS(), y + 3.0));
    let loop_guard_target = Target::new(mtm, move || {
        let on = crate::app::try_with_state(|s| s.settings.loop_guard).unwrap_or(false);
        crate::app::set_loop_guard(!on);
    });
    let loop_guard = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_LOOP_GUARD()),
            Some(&loop_guard_target),
            Some(Target::selector()),
            mtm,
        )
    };
    loop_guard.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&loop_guard);
    targets.push(loop_guard_target);
    let loop_hint = ui::label(mtm, pw_i18n::SETTINGS_LOOP_GUARD_HINT(), 11.0);
    loop_hint.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    loop_hint.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    loop_hint.setFrame(ui::rect(CONTROL_X + 20.0, y + 22.0, CONTROL_W - 20.0, 30.0));
    root.addSubview(&loop_hint);

    // A trackpad pinch magnifies (off unless the user turns it on).
    y += 60.0;
    let pinch_target = Target::new(mtm, move || {
        crate::app::set_pinch_zoom(!crate::app::pinch_zoom());
    });
    let pinch_zoom = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(pw_i18n::SETTINGS_PINCH_ZOOM()),
            Some(&pinch_target),
            Some(Target::selector()),
            mtm,
        )
    };
    pinch_zoom.setFrame(ui::rect(CONTROL_X, y, CONTROL_W, 20.0));
    root.addSubview(&pinch_zoom);
    targets.push(pinch_target);
    let pinch_hint = ui::label(mtm, pw_i18n::SETTINGS_PINCH_ZOOM_HINT(), 11.0);
    pinch_hint.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    pinch_hint.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    pinch_hint.setFrame(ui::rect(CONTROL_X + 20.0, y + 22.0, CONTROL_W - 20.0, 30.0));
    root.addSubview(&pinch_hint);

    window.setContentView(Some(&root));
    Open {
        window,
        _delegate: delegate,
        appearance,
        tabs,
        collapse,
        language,
        share_passwords,
        private_passwords,
        loop_guard,
        pinch_zoom,
        translucent,
        accents,
        tints,
        accent_own,
        tint_own,
        _targets: targets,
    }
}

/// Test hooks: whether it is open, and what its controls show.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> serde_json::Value {
    OPEN.with(|o| {
        let o = o.borrow();
        match o.as_ref() {
            None => serde_json::json!({ "open": false }),
            Some(open) => serde_json::json!({
                "open": open.window.isVisible(),
                "appearance": open.appearance.selectedSegment(),
                "tabs": open.tabs.selectedSegment(),
                "collapse": open.collapse.state() == 1,
                "collapse_enabled": open.collapse.isEnabled(),
                "language": open.language.titleOfSelectedItem().map(|t| t.to_string()),
                "language_choice": crate::app::try_with_state(|s| s.settings.language.clone()).flatten(),
                "share_passwords": open.share_passwords.state() == 1,
                "private_passwords": open.private_passwords.state() == 1,
                "translucent": open.translucent.state() == 1,
                "loop_guard": open.loop_guard.state() == 1,
                "pinch_zoom": open.pinch_zoom.state() == 1,
                "accent_own": own_color(false).map(Swatch::name),
                "tint_own": own_color(true).map(Swatch::name),
            }),
        }
    })
}

/// Test hooks: the window's content drawn into a PNG at `path` (no screen capture: the views draw themselves).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_shot(path: &str) -> bool {
    let view = OPEN.with(|o| o.borrow().as_ref().and_then(|o| o.window.contentView()));
    let Some(view) = view else { return false };
    let bounds = view.bounds();
    let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(bounds) else {
        return false;
    };
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
    let png = unsafe {
        rep.representationUsingType_properties(
            objc2_app_kit::NSBitmapImageFileType::PNG,
            &objc2_foundation::NSDictionary::new(),
        )
    };
    // io-ok: test hook only, one picture for a person to look at
    png.is_some_and(|d| std::fs::write(path, d.to_vec()).is_ok())
}

/// Test hooks: picks a swatch as a click would ("accent:green", "tint:none").
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_pick(what: &str) -> bool {
    let Some((row, name)) = what.split_once(':') else {
        return false;
    };
    if row == "loop_guard" {
        // As a click on the checkbox would.
        let button = OPEN.with(|o| o.borrow().as_ref().map(|o| o.loop_guard.clone()));
        let on = crate::app::try_with_state(|s| s.settings.loop_guard).unwrap_or(false);
        return match (button, name) {
            (Some(b), "on" | "off") => {
                if on != (name == "on") {
                    unsafe { b.performClick(None) };
                }
                true
            }
            _ => false,
        };
    }
    if row == "language" {
        // As a pick in the menu would: "system" or a pack's code.
        let popup = OPEN.with(|o| o.borrow().as_ref().map(|o| o.language.clone()));
        let index = if name == "system" {
            Some(0)
        } else {
            pw_i18n::LANGUAGES
                .iter()
                .position(|(c, _)| *c == name)
                .map(|i| i + 1)
        };
        return match (popup, index) {
            (Some(p), Some(i)) => {
                p.selectItemAtIndex(i as isize);
                unsafe { p.sendAction_to(p.action(), p.target().as_deref()) }
            }
            _ => false,
        };
    }
    if row == "pinch_zoom" {
        // As a click on the checkbox would.
        let button = OPEN.with(|o| o.borrow().as_ref().map(|o| o.pinch_zoom.clone()));
        let on = crate::app::pinch_zoom();
        return match (button, name) {
            (Some(b), "on" | "off") => {
                if on != (name == "on") {
                    unsafe { b.performClick(None) };
                }
                true
            }
            _ => false,
        };
    }
    if row == "private_passwords" {
        let button = OPEN.with(|o| o.borrow().as_ref().map(|o| o.private_passwords.clone()));
        let on = crate::app::private_passwords();
        return match (button, name) {
            (Some(b), "on" | "off") => {
                if on != (name == "on") {
                    unsafe { b.performClick(None) };
                }
                true
            }
            _ => false,
        };
    }
    if row == "translucent" {
        // As a click on the checkbox would.
        let button = OPEN.with(|o| o.borrow().as_ref().map(|o| o.translucent.clone()));
        let on = crate::app::try_with_state(|s| s.settings.translucent).unwrap_or(false);
        return match (button, name) {
            (Some(b), "on" | "off") => {
                if on != (name == "on") {
                    unsafe { b.performClick(None) };
                }
                true
            }
            _ => false,
        };
    }
    if let Some(Swatch::Custom(_)) = Swatch::named(name).filter(|_| name.starts_with('#')) {
        // As a pick in the colors panel would. The panel isn't opened.
        let Some(Swatch::Custom(rgb)) = Swatch::named(name) else {
            return false;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        if OPEN.with(|o| o.borrow().is_none()) {
            return false;
        }
        pick_own(mtm, row == "tint", rgb);
        return true;
    }
    let value = if name == "none" || name == "system" {
        None
    } else {
        match Swatch::named(name) {
            Some(s) => Some(s),
            None => return false,
        }
    };
    let view = OPEN.with(|o| {
        let o = o.borrow();
        let open = o.as_ref()?;
        let list = if row == "tint" {
            &open.tints
        } else {
            &open.accents
        };
        list.iter()
            .find(|(v, _)| *v == value)
            .map(|(_, view)| view.clone())
    });
    match view {
        Some(v) => {
            use objc2_app_kit::NSAccessibility;
            v.accessibilityPerformPress()
        }
        None => false,
    }
}

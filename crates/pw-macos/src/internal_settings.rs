//! `purowser://settings`: the page's strings and routes. Appearance (theme, accent, tint, the frame), tabs (where
//! they are, how tall the bars at the window's top are), language,
//! passwords, what Purowser does when an agent asks (D-42), and the experiments. A change applies at once, except
//! one that widens what agents may do (sharing saved passwords, an approval set to Allow): that waits for the
//! browser's own confirmation, a sheet on the window (`internal_pages::confirm`). Routes take the value wanted,
//! never a toggle, and what widens is decided here from before and after, never from what the page says.

use objc2::MainThreadMarker;
use pw_core::approvals::{Answer, Approval};
use pw_core::settings::{Appearance, BarSize, JournalAge, Swatch, TabLayout};
use pw_i18n as l;
use serde_json::{Value, json};

pub fn strings() -> Value {
    let mut strings = json!({
        "lang": l::LANGUAGE_CODE(),
        "title": l::SETTINGS_TITLE(),
        "appearance": l::SETTINGS_APPEARANCE(),
        "appearance_system": l::SETTINGS_APPEARANCE_SYSTEM(),
        "appearance_light": l::SETTINGS_APPEARANCE_LIGHT(),
        "appearance_dark": l::SETTINGS_APPEARANCE_DARK(),
        "accent": l::SETTINGS_ACCENT(),
        "tint": l::SETTINGS_TINT(),
        "accent_hint": l::SETTINGS_ACCENT_HINT(),
        "tint_hint": l::SETTINGS_TINT_HINT(),
        "swatch_system": l::SETTINGS_SWATCH_SYSTEM(),
        "swatch_none": l::SETTINGS_SWATCH_NONE(),
        "swatch_custom": l::SETTINGS_SWATCH_CUSTOM(),
        "translucent": l::SETTINGS_TRANSLUCENT(),
        "tabs": l::SETTINGS_TABS(),
        "tabs_top": l::SETTINGS_TABS_TOP(),
        "tabs_left": l::SETTINGS_TABS_LEFT(),
        "tabs_right": l::SETTINGS_TABS_RIGHT(),
        "tabs_collapse": l::SETTINGS_TABS_COLLAPSE(),
        "language": l::SETTINGS_LANGUAGE(),
        "language_hint": l::SETTINGS_LANGUAGE_HINT(),
        "passwords": l::SETTINGS_PAGE_PASSWORDS(),
        "passwords_open": l::SETTINGS_PAGE_PASSWORDS_OPEN(),
        "share_passwords": l::SETTINGS_SHARE_PASSWORDS(),
        "share_passwords_hint": l::SETTINGS_SHARE_PASSWORDS_HINT(),
        "private_passwords": l::SETTINGS_PRIVATE_PASSWORDS(),
        "agents": l::SETTINGS_PAGE_AGENTS(),
        "approvals_intro": l::APPROVALS_INTRO(),
        "approvals_fixed": l::APPROVALS_FIXED(),
        "ask": l::APPROVALS_ASK(),
        "allow": l::APPROVALS_ALLOW(),
        "refuse": l::APPROVALS_REFUSE(),
        "experiments": l::SETTINGS_PAGE_EXPERIMENTS(),
        "mode": l::SETTINGS_PAGE_MODE(),
        "tabs_where": l::SETTINGS_PAGE_TABS_WHERE(),
        "ui_language": l::SETTINGS_PAGE_UI_LANGUAGE(),
        "saved": l::SETTINGS_PAGE_SAVED(),
        "loop_guard": l::SETTINGS_LOOP_GUARD(),
        "loop_guard_hint": l::SETTINGS_LOOP_GUARD_HINT(),
        "pinch_zoom": l::SETTINGS_PINCH_ZOOM(),
        "pinch_zoom_hint": l::SETTINGS_PINCH_ZOOM_HINT(),
    });
    // Import from another browser (apart: one `json!` that long is past the macro's depth).
    if let Some(o) = strings.as_object_mut() {
        for (k, v) in [
            ("import", l::SETTINGS_IMPORT()),
            ("import_button", l::SETTINGS_IMPORT_BUTTON()),
            ("import_hint", l::SETTINGS_IMPORT_HINT()),
            ("import_none", l::SETTINGS_IMPORT_NONE()),
            ("import_running", l::SETTINGS_IMPORT_RUNNING()),
            ("import_done", l::SETTINGS_IMPORT_DONE()),
            ("import_failed", l::SETTINGS_IMPORT_FAILED()),
            ("import_undo", l::SETTINGS_IMPORT_UNDO()),
            ("import_needs_access", l::SETTINGS_IMPORT_NEEDS_ACCESS()),
            ("import_open_privacy", l::SETTINGS_IMPORT_OPEN_PRIVACY()),
            ("import_undone", l::SETTINGS_IMPORT_UNDONE()),
            ("typing", l::SETTINGS_TYPING()),
            ("typing_changes", l::SETTINGS_TYPING_CHANGES()),
            ("typing_changes_hint", l::SETTINGS_TYPING_CHANGES_HINT()),
            ("journal", l::SETTINGS_JOURNAL()),
            ("journal_days", l::SETTINGS_JOURNAL_DAYS()),
            ("journal_days_hint", l::SETTINGS_JOURNAL_DAYS_HINT()),
            ("journal_never", l::SETTINGS_JOURNAL_NEVER()),
            ("journal_year", l::SETTINGS_JOURNAL_YEAR()),
            ("journal_n_days", l::SETTINGS_JOURNAL_N_DAYS()),
            ("bars", l::SETTINGS_BARS()),
            ("bars_hint", l::SETTINGS_BARS_HINT()),
            ("bars_compact", l::SETTINGS_BARS_COMPACT()),
            ("bars_roomy", l::SETTINGS_BARS_ROOMY()),
            ("language_missing", l::SETTINGS_LANGUAGE_MISSING()),
            ("language_refused", l::SETTINGS_LANGUAGE_REFUSED()),
            ("language_wish", l::SETTINGS_LANGUAGE_WISH()),
            ("language_wish_open", l::SETTINGS_LANGUAGE_WISH_OPEN()),
            ("language_add", l::SETTINGS_LANGUAGE_ADD()),
            ("language_add_title", l::SETTINGS_LANGUAGE_ADD_TITLE()),
            ("language_add_which", l::SETTINGS_LANGUAGE_ADD_WHICH()),
            ("language_add_letters", l::SETTINGS_LANGUAGE_ADD_LETTERS()),
            ("language_add_built_in", l::SETTINGS_LANGUAGE_ADD_BUILT_IN()),
            ("language_add_how", l::SETTINGS_LANGUAGE_ADD_HOW()),
            ("language_add_copy", l::SETTINGS_LANGUAGE_ADD_COPY()),
            ("language_add_done", l::SETTINGS_LANGUAGE_ADD_DONE()),
            ("language_add_failed", l::SETTINGS_LANGUAGE_ADD_FAILED()),
            ("copied", l::ABOUT_COPIED()),
            ("show_in_finder", l::ABOUT_SHOW_IN_FINDER()),
        ] {
            o.insert(k.into(), v.into());
        }
    }
    strings
}

pub fn post(route: &str, body: &Value) -> Option<Value> {
    let mtm = MainThreadMarker::new()?;
    match route {
        "state" => Some(state()),
        // Another browser's bookmarks and history, read off the main thread; the page hears when it is done.
        "import" => Some(
            json!({ "started": crate::import::start(body["id"].as_str().unwrap_or_default()) }),
        ),
        // System Settings at Full Disk Access (Safari's files need it).
        "open_privacy" => {
            crate::import::open_full_disk_access();
            Some(json!({ "opened": true }))
        }
        // What imports of that profile added and the user left as it was, taken away.
        "import_undo" => {
            Some(json!({ "undone": crate::import::undo(body["id"].as_str().unwrap_or_default()) }))
        }
        "set" => Some(set(mtm, body)),
        // Add Language…: the window with the folder, the language typed in it, what an agent is given, and the folder in
        // the Finder.
        "language_add" => Some(crate::languages::add()),
        "language_name" => Some(crate::languages::name(
            body["name"].as_str().unwrap_or_default(),
        )),
        "language_copy" => Some(crate::languages::copy_for_agent(
            body["name"].as_str().unwrap_or_default(),
        )),
        "language_folder" => Some(crate::languages::show_folder()),
        "passwords" => {
            crate::window::defer(move || {
                crate::app::show_internal_page(mtm, "purowser://passwords")
            });
            Some(json!({ "opened": true }))
        }
        _ => None,
    }
}

/// A settings value by its name in the settings file ("system", "left").
fn name_of<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn css(color: &objc2_app_kit::NSColor) -> Option<String> {
    crate::theme::rgb_of(color).map(|c| c.hex())
}

/// What an approval is, as the user reads it.
pub fn approval_title(a: Approval) -> &'static str {
    match a {
        Approval::TabCopy => l::APPROVALS_TAB_COPY(),
        Approval::TabAccess => l::APPROVALS_TAB_ACCESS(),
        Approval::Decrypt => l::APPROVALS_DECRYPT(),
        Approval::NetworkContents => l::APPROVALS_NETWORK_CONTENTS(),
        Approval::SignIn => l::APPROVALS_SIGN_IN(),
        Approval::OwnSignIns => l::APPROVALS_OWN_SIGN_INS(),
        Approval::SharedSignIns => l::APPROVALS_SHARED_SIGN_INS(),
        Approval::ExportData => l::APPROVALS_EXPORT_DATA(),
        Approval::ImportData => l::APPROVALS_IMPORT_DATA(),
        Approval::CardAndCodeFields => l::APPROVALS_CARD_AND_CODE_FIELDS(),
        Approval::Sends => l::APPROVALS_SENDS(),
    }
}

/// Everything the page shows, as it is now.
pub fn state() -> Value {
    let Some(s) = crate::app::try_with_state(|s| s.settings.clone()) else {
        return json!({});
    };
    let (layout, collapsed) = crate::app::tab_layout();
    let swatches: Vec<Value> = Swatch::ALL
        .iter()
        .map(|&sw| {
            json!({
                "value": sw.name(),
                "label": swatch_label(sw),
                "css": css(&crate::theme::color(sw)),
            })
        })
        .collect();
    let system_language = crate::app::system_language();
    let system_language = pw_i18n::languages()
        .find(|(code, _)| *code == system_language)
        .map_or("", |(_, name)| name);
    let languages: Vec<Value> = pw_i18n::languages()
        .map(|(code, name)| json!({ "code": code, "name": name }))
        .collect();
    let approvals: Vec<Value> = Approval::ALL
        .iter()
        .map(|&a| {
            json!({
                "name": a.name(),
                "label": approval_title(a),
                "answer": crate::approvals::answer(a).name(),
                "fixed": crate::approvals::fixed(a),
            })
        })
        .collect();
    json!({
        "appearance": name_of(s.appearance),
        "accent": s.accent.map(Swatch::name),
        "tint": s.tint.map(Swatch::name),
        "swatches": swatches,
        "system_accent": css(&objc2_app_kit::NSColor::controlAccentColor()),
        "translucent": s.translucent,
        "tabs": name_of(layout),
        "collapsed": collapsed,
        "bars": name_of(s.bars),
        "language": s.language,
        "language_system": pw_i18n::fill(l::SETTINGS_LANGUAGE_SYSTEM(), &[("language", system_language)]),
        "languages": languages,
        "language_waits": crate::app::language_to_come().map(|(code, name)| language_waits(code, name)),
        "language_missing": pw_i18n::missing(),
        "language_in_force": pw_i18n::language(),
        "languages_refused": crate::languages::refused(),
        "language_issue": crate::languages::issue(),
        "share_passwords": crate::passwords::shared_setting(),
        "private_passwords": s.private_passwords,
        "loop_guard": s.loop_guard,
        "pinch_zoom": s.pinch_zoom,
        "source_wrap": s.source_wrap,
        "typing_changes": s.typing_changes,
        "journal_days": s.journal_days,
        "imports": imports(),
        "approvals": approvals,
    })
}

/// The word that a newly chosen language waits for a restart, said in that language: whoever picks one reads it. In the
/// language in force when the chosen one is a file of the user's own without this text.
fn language_waits(code: &str, name: &str) -> Value {
    let theirs = pw_i18n::said_in(code, "settings.language_waits");
    let text = theirs.unwrap_or(l::SETTINGS_LANGUAGE_WAITS());
    json!({
        "text": pw_i18n::fill(text, &[("language", name)]),
        "lang": theirs.and_then(|_| pw_i18n::said_in(code, "language.code")),
    })
}

/// The profiles of other browsers on this Mac, and what importing each did this session.
fn imports() -> Vec<Value> {
    crate::import::sources()
        .into_iter()
        .map(|s| {
            let outcome = crate::import::outcome(&s.id).map(|o| match o {
                crate::import::Outcome::Running => json!({ "running": true }),
                crate::import::Outcome::Done { bookmarks, pages } => {
                    json!({ "bookmarks": bookmarks, "pages": pages })
                }
                crate::import::Outcome::Failed(why) => json!({ "failed": why }),
                crate::import::Outcome::NeedsAccess => json!({ "needs_access": true }),
                crate::import::Outcome::Undone { bookmarks, pages } => {
                    json!({ "undone": true, "bookmarks": bookmarks, "pages": pages })
                }
            });
            json!({
                "id": s.id,
                "label": s.label,
                "outcome": outcome,
                "undoable": crate::import::undoable(&s.id),
            })
        })
        .collect()
}

fn swatch_label(s: Swatch) -> &'static str {
    match s {
        Swatch::Blue => l::SETTINGS_SWATCH_BLUE(),
        Swatch::Green => l::SETTINGS_SWATCH_GREEN(),
        Swatch::Orange => l::SETTINGS_SWATCH_ORANGE(),
        Swatch::Pink => l::SETTINGS_SWATCH_PINK(),
        Swatch::Graphite => l::SETTINGS_SWATCH_GRAPHITE(),
        Swatch::Custom(_) => l::SETTINGS_SWATCH_CUSTOM(),
    }
}

/// `{setting, value}` (and `name` for an approval; `key` is the page's own key, as on every request) → `{"applied": true}`, `{"pending": true}` (the browser asks the user
/// first; the page hears `pw-changed` if they allow it), or `{"applied": false}` (not a setting, not a value, or
/// fixed for this session).
pub fn set(mtm: MainThreadMarker, body: &Value) -> Value {
    let key = body["setting"].as_str().unwrap_or_default();
    let text = body["value"].as_str();
    let on = body["value"].as_bool();
    let applied = |done: bool| json!({ "applied": done });
    match (key, text, on) {
        ("appearance", Some(v), _) => match pw_core::settings::parse::<Appearance>(v) {
            Some(a) => {
                crate::app::set_theme(mtm, Some(a), None, None);
                applied(true)
            }
            None => applied(false),
        },
        ("accent" | "tint", Some(v), _) => {
            let none = if key == "accent" { "system" } else { "none" };
            let value = if v == none {
                Some(None)
            } else {
                Swatch::named(v).map(Some)
            };
            let Some(value) = value else {
                return applied(false);
            };
            if key == "accent" {
                crate::app::set_theme(mtm, None, Some(value), None);
            } else {
                crate::app::set_theme(mtm, None, None, Some(value));
            }
            applied(true)
        }
        ("translucent", _, Some(b)) => {
            crate::app::set_translucent(mtm, b);
            applied(true)
        }
        ("tabs", Some(v), _) => match TabLayout::parse(v) {
            Some(layout) => {
                crate::app::set_tab_layout(layout, crate::app::tab_layout().1);
                applied(true)
            }
            None => applied(false),
        },
        ("collapsed", _, Some(b)) => {
            crate::app::set_tab_layout(crate::app::tab_layout().0, b);
            applied(true)
        }
        ("bars", Some(v), _) => match pw_core::settings::parse::<BarSize>(v) {
            Some(size) => {
                crate::app::set_bars(size);
                applied(true)
            }
            None => applied(false),
        },
        ("language", Some(v), _) => {
            let choice = if v == "system" {
                None
            } else if pw_i18n::languages().any(|(code, _)| code == v) {
                Some(v.to_string())
            } else {
                return applied(false);
            };
            crate::app::set_language(choice);
            applied(true)
        }
        ("share_passwords", _, Some(true)) if !crate::passwords::shared_setting() => {
            crate::internal_pages::confirm(
                mtm,
                l::SETTINGS_PAGE_SHARE_CONFIRM(),
                l::SETTINGS_SHARE_PASSWORDS_HINT(),
                l::SETTINGS_PAGE_SHARE(),
                || {},
                || crate::app::set_share_passwords(true),
            );
            json!({ "pending": true })
        }
        ("share_passwords", _, Some(b)) => {
            crate::app::set_share_passwords(b);
            applied(true)
        }
        ("private_passwords", _, Some(b)) => {
            crate::app::set_private_passwords(b);
            applied(true)
        }
        ("loop_guard", _, Some(b)) => {
            crate::app::set_loop_guard(b);
            applied(true)
        }
        ("pinch_zoom", _, Some(b)) => {
            crate::app::set_pinch_zoom(b);
            applied(true)
        }
        ("typing_changes", _, Some(b)) => {
            crate::app::set_typing_changes(mtm, b);
            applied(true)
        }
        ("journal_days", ..) => match JournalAge::from_value(&body["value"]) {
            Some(age) => {
                set_journal_days(age);
                json!({ "pending": true })
            }
            None => applied(false),
        },
        ("approval", Some(v), _) => set_approval(mtm, body["name"].as_str().unwrap_or_default(), v),
        _ => applied(false),
    }
}

/// How long journals are kept. A time by which some would be deleted at once only after the browser's confirmation.
fn set_journal_days(age: JournalAge) {
    std::thread::spawn(move || {
        let over = crate::journal::over_at(age);
        dispatch2::DispatchQueue::main().exec_async(move || {
            if over == 0 {
                return crate::app::set_journal_days(age);
            }
            let n = over.to_string();
            let title = match over {
                1 => l::SETTINGS_JOURNAL_CONFIRM_ONE().into(),
                _ => pw_i18n::fill(l::SETTINGS_JOURNAL_CONFIRM(), &[("n", &n)]),
            };
            crate::internal_pages::confirm(
                MainThreadMarker::new().expect("main thread"),
                &title,
                l::SETTINGS_JOURNAL_CONFIRM_DETAIL(),
                l::SETTINGS_JOURNAL_CONFIRM_YES(),
                || {},
                move || crate::app::set_journal_days(age),
            );
        });
    });
}

/// An approval's answer. Allow, where it wasn't already, only after the browser's confirmation; one the daemon fixed
/// for this session never changes here.
fn set_approval(mtm: MainThreadMarker, name: &str, answer: &str) -> Value {
    let (Some(a), Some(answer)) = (Approval::from_name(name), Answer::from_name(answer)) else {
        return json!({ "applied": false });
    };
    if crate::approvals::fixed(a) {
        return json!({ "applied": false, "error": "fixed" });
    }
    let write = move || {
        if let Err(e) = crate::approvals::set(a, Some(answer)) {
            crate::log::log(format!("approvals: {e}"));
        }
        crate::internal_pages::changed("settings");
    };
    if answer == Answer::Allow && crate::approvals::answer(a) != Answer::Allow {
        crate::internal_pages::confirm(
            mtm,
            l::SETTINGS_PAGE_ALLOW_CONFIRM(),
            &pw_i18n::fill(
                l::SETTINGS_PAGE_ALLOW_DETAIL(),
                &[("approval", approval_title(a))],
            ),
            l::APPROVALS_ALLOW(),
            || {},
            write,
        );
        return json!({ "pending": true });
    }
    write();
    json!({ "applied": true })
}

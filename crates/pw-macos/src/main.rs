//! Purowser macOS app.

#[cfg(target_os = "macos")]
mod address;
#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod approvals;
#[cfg(target_os = "macos")]
#[cfg(target_os = "macos")]
mod assistant;
#[cfg(target_os = "macos")]
mod bookmark_menu;
#[cfg(target_os = "macos")]
mod charset;
#[cfg(target_os = "macos")]
mod clear_data;
#[cfg(target_os = "macos")]
mod clipboard;
#[cfg(target_os = "macos")]
mod control;
#[cfg(target_os = "macos")]
mod credentials;
#[cfg(target_os = "macos")]
mod download_badge;
#[cfg(target_os = "macos")]
mod downloads;
#[cfg(target_os = "macos")]
mod downloads_panel;
#[cfg(target_os = "macos")]
mod events;
#[cfg(target_os = "macos")]
mod export;
#[cfg(target_os = "macos")]
mod favicon;
#[cfg(target_os = "macos")]
mod find_bar;
#[cfg(target_os = "macos")]
mod full_screen;
#[cfg(all(target_os = "macos", feature = "test-hooks"))]
mod hooks;
mod import;
/// The Agent Inspector: a page beside what an agent is given of it.
mod inspector;
mod internal_bookmarks;
mod internal_journal;
mod internal_pages;
mod internal_passwords;
mod internal_play;
mod internal_settings;
mod internal_usage;
mod internal_workflows;
#[cfg(target_os = "macos")]
mod journal;
#[cfg(target_os = "macos")]
mod kept_menus;
#[cfg(target_os = "macos")]
mod keyboard;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod languages;
#[cfg(target_os = "macos")]
mod log;
#[cfg(target_os = "macos")]
mod memory;
mod menu;
mod menu_words;
#[cfg(target_os = "macos")]
mod metrics;
#[cfg(target_os = "macos")]
mod native_drag;
#[cfg(target_os = "macos")]
mod native_ui;
#[cfg(target_os = "macos")]
mod net;
#[cfg(target_os = "macos")]
mod network_panel;
#[cfg(target_os = "macos")]
mod newtab;
#[cfg(target_os = "macos")]
mod notes;
#[cfg(target_os = "macos")]
mod notes_panel;
#[cfg(target_os = "macos")]
mod notifications;
mod online;
#[cfg(target_os = "macos")]
mod own_client;
mod page;
#[cfg(target_os = "macos")]
mod pages;
#[cfg(target_os = "macos")]
mod password_actions;
#[cfg(target_os = "macos")]
mod passwords;
#[cfg(target_os = "macos")]
mod permissions;
#[cfg(target_os = "macos")]
mod persist;
#[cfg(target_os = "macos")]
mod picture;
mod pinch;
mod pointer;
#[cfg(target_os = "macos")]
mod popup;
#[cfg(target_os = "macos")]
mod private_mark;
#[cfg(target_os = "macos")]
mod requests;
#[cfg(target_os = "macos")]
mod resources;
#[cfg(target_os = "macos")]
mod search_suggest;
#[cfg(target_os = "macos")]
mod secret_key;
#[cfg(target_os = "macos")]
#[cfg(target_os = "macos")]
mod site_data;
#[cfg(target_os = "macos")]
mod site_panel;
mod site_policy;
#[cfg(target_os = "macos")]
mod stall;
#[cfg(target_os = "macos")]
mod step_words;
#[cfg(target_os = "macos")]
mod suggest;
#[cfg(target_os = "macos")]
mod tab_card;
#[cfg(target_os = "macos")]
mod tabstrip;
#[cfg(target_os = "macos")]
mod theme;
#[cfg(target_os = "macos")]
mod thumbnail;
#[cfg(target_os = "macos")]
mod typing;
#[cfg(target_os = "macos")]
mod typing_changes;
#[cfg(target_os = "macos")]
mod ui;
#[cfg(target_os = "macos")]
mod unseen;
mod updater;
mod view_source;
#[cfg(target_os = "macos")]
mod web_keys;
#[cfg(target_os = "macos")]
mod webview;
#[cfg(target_os = "macos")]
mod window;
#[cfg(target_os = "macos")]
mod words;
#[cfg(target_os = "macos")]
mod workflows;
#[cfg(target_os = "macos")]
#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    app::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("pw-macos only runs on macOS");
}

//! `purowser://bookmarks`: the page's strings and routes. The bookmarks in the bar's order; move one, change its name
//! and address, remove one, put a removed one back. Every change goes through `app::edit_bookmarks` (saved, the bar
//! and the star redrawn, open bookmarks pages told).

use pw_i18n as l;

pub fn strings() -> serde_json::Value {
    serde_json::json!({
        "lang": l::language(),
        "title": l::BOOKMARKS_PAGE_TITLE(),
        "search": l::BOOKMARKS_PAGE_SEARCH(),
        "empty": l::BOOKMARKS_PAGE_EMPTY(),
        "no_match": l::BOOKMARKS_PAGE_NO_MATCH(),
        "lede": l::BOOKMARKS_PAGE_LEDE(),
        "drag": l::BOOKMARKS_PAGE_DRAG(),
        "edit": l::BOOKMARKS_PAGE_EDIT(),
        "remove": l::BOOKMARKS_REMOVE(),
        "name": l::BOOKMARKS_NAME(),
        "address": l::BOOKMARKS_ADDRESS(),
        "save": l::BOOKMARKS_SAVE(),
        "cancel": l::HISTORY_CANCEL(),
        "bad_address": l::BOOKMARKS_PAGE_BAD_ADDRESS(),
        "address_taken": l::BOOKMARKS_PAGE_ADDRESS_TAKEN(),
        "moved": l::BOOKMARKS_PAGE_MOVED(),
        "removed": l::BOOKMARKS_PAGE_REMOVED(),
        "undo": l::BOOKMARKS_PAGE_UNDO(),
    })
}

pub fn post(route: &str, body: &serde_json::Value) -> Option<serde_json::Value> {
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
    match route {
        "list" => Some(list()),
        "icons" => Some(crate::internal_pages::icons_answer(body)),
        "move" => {
            let to = body["to"].as_u64().unwrap_or(u64::MAX) as usize;
            let url = text("url");
            Some(
                serde_json::json!({ "moved": crate::app::edit_bookmarks(|b| b.move_to(&url, to)) }),
            )
        }
        "remove" => {
            let url = text("url");
            let removed = crate::app::edit_bookmarks(|b| {
                let had = b.contains(&url);
                b.remove(&url);
                had
            });
            Some(serde_json::json!({ "removed": removed }))
        }
        "edit" => Some(edit(&text("url"), &text("title"), &text("address"))),
        "add" => {
            let to = body["to"].as_u64().unwrap_or(u64::MAX) as usize;
            Some(add(&text("url"), &text("title"), to))
        }
        _ => None,
    }
}

/// `{}` → `{"items": [{url, title, site}], "icons": {site: data address}}`, in the bar's order.
fn list() -> serde_json::Value {
    let items = crate::app::with_state(|s| s.bookmarks.items().to_vec()).unwrap_or_default();
    let items: Vec<serde_json::Value> = items
        .into_iter()
        .map(|b| {
            serde_json::json!({
                "url": b.url,
                "title": b.title,
                "site": crate::favicon::key(&b.url),
            })
        })
        .collect();
    let sites = items
        .iter()
        .filter_map(|b| b["site"].as_str().map(str::to_string))
        .collect();
    serde_json::json!({ "items": items, "icons": crate::internal_pages::icons(sites) })
}

/// The address as typed in the address field makes it: a web address, never words to search for.
fn web_address(text: &str) -> Option<String> {
    match pw_core::input::resolve(text, pw_core::input::DEFAULT_SEARCH) {
        Some(pw_core::input::Resolved::Url(u)) => Some(u),
        _ => None,
    }
}

/// `{url, title, address}` → `{"saved": true, "url"}` with the bookmark's address now, or `{"saved": false,
/// "error": "address" | "taken"}` when the address isn't one or another bookmark has it (nothing changes then).
fn edit(url: &str, title: &str, address: &str) -> serde_json::Value {
    // Left as it was: the same address, not the typed form of it.
    let new = if address.trim() == url {
        Some(url.to_string())
    } else {
        web_address(address)
    };
    let Some(new) = new else {
        return serde_json::json!({ "saved": false, "error": "address" });
    };
    let mut taken = false;
    let saved = crate::app::edit_bookmarks(|b| {
        if !b.contains(url) {
            return false;
        }
        if new != url && b.contains(&new) {
            taken = true;
            return false;
        }
        let mut changed = b.rename(url, title);
        if new != url {
            changed |= b.set_url(url, &new);
        }
        changed
    });
    if taken {
        return serde_json::json!({ "saved": false, "error": "taken" });
    }
    serde_json::json!({ "saved": saved, "url": if saved { new } else { url.to_string() } })
}

/// `{url, title, to}` → `{"added": bool}`: a removed bookmark back at its place (Undo). Not one already there.
fn add(url: &str, title: &str, to: usize) -> serde_json::Value {
    // Only an address (the one it had), never anything else the request might carry.
    if web_address(url).is_none() {
        return serde_json::json!({ "added": false });
    }
    let added = crate::app::edit_bookmarks(|b| {
        if b.contains(url) {
            return false;
        }
        b.toggle(url, title);
        b.move_to(url, to);
        true
    });
    serde_json::json!({ "added": added })
}

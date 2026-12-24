//! The assistant's conversations, kept in the profile: closing the panel loses nothing, and the panel lists them
//! to go back to. One file per conversation in `<profile>/assistant/sessions/`, written by the browser for the panel's
//! page (which has no storage of its own). What a conversation holds was masked before the model saw it; pictures
//! (screenshots) are left out of what is kept.
//!
//! The file work runs off the main thread; the page's request is answered on it.

use std::path::{Path, PathBuf};

use objc2::Message;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{NSData, NSURL};
use objc2_web_kit::WKURLSchemeTask;
use serde_json::{Value, json};

use super::Host;

/// The most a conversation file may hold.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// How many conversations the list shows (newest first).
const LISTED: usize = 200;

fn dir() -> Option<PathBuf> {
    Some(
        crate::passwords::profile()?
            .join("assistant")
            .join("sessions"),
    )
}

/// Whether `id` can name a conversation: what the page sends is checked before it becomes a file name.
fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The conversations, newest first: id, title, when it changed, how many messages.
fn list(dir: &Path) -> Value {
    let mut all: Vec<Value> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let v: Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            Some(json!({
                "id": v["id"], "title": v["title"], "updated": v["updated"],
                "count": v["messages"].as_array().map_or(0, Vec::len),
            }))
        })
        .collect();
    all.sort_by(|a, b| {
        b["updated"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["updated"].as_f64().unwrap_or(0.0))
    });
    all.truncate(LISTED);
    Value::Array(all)
}

/// A conversation as the page keeps it: pictures left out (a screenshot's data is large and the model saw it once).
fn without_pictures(mut v: Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(o) => {
                if o.get("type").and_then(Value::as_str) == Some("image") {
                    o.insert("data".into(), json!(""));
                    o.insert("left_out".into(), json!(true));
                }
                for (_, x) in o.iter_mut() {
                    walk(x);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

/// A request of the page's under `/sessions`: `GET /sessions` lists, `GET /sessions/<id>` reads one, `POST` keeps one,
/// `DELETE` forgets one.
pub(super) fn serve(
    host: &Host,
    task: &ProtocolObject<dyn WKURLSchemeTask>,
    url: &NSURL,
    path: &str,
) {
    let refuse = |status: isize| {
        host.respond(task, url, status, "text/plain");
        host.finish(task);
    };
    let Some(dir) = dir() else {
        return refuse(503);
    };
    let request = unsafe { task.request() };
    let method = request
        .HTTPMethod()
        .map_or_else(|| "GET".to_string(), |m| m.to_string());
    let id = path
        .strip_prefix("/sessions")
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    if !id.is_empty() && !valid(&id) {
        return refuse(400);
    }
    let body = request.HTTPBody().map(|b| b.to_vec());
    let (host, task, url) = (host.retain(), task.retain(), url.retain());
    let work = move || -> (isize, Vec<u8>) {
        let file = dir.join(format!("{id}.json"));
        match (method.as_str(), id.is_empty()) {
            ("GET", true) => (200, list(&dir).to_string().into_bytes()),
            ("GET", false) => match std::fs::read(&file) {
                Ok(bytes) => (200, bytes),
                Err(_) => (404, Vec::new()),
            },
            ("POST", false) => {
                // The limit is on what is kept: pictures aren't, so they don't count (what arrives is bounded too).
                let Some(body) = body.filter(|b| b.len() <= 8 * MAX_BYTES) else {
                    return (413, Vec::new());
                };
                let Some(mut v) = pw_protocol::js::from_js_bytes::<Value>(&body) else {
                    return (400, Vec::new());
                };
                v["id"] = json!(id);
                let kept = without_pictures(v).to_string();
                if kept.len() > MAX_BYTES {
                    return (413, Vec::new());
                }
                let _ = std::fs::create_dir_all(&dir);
                match pw_core::session::write_file(&file, kept.as_bytes(), true) {
                    Ok(()) => (200, b"{}".to_vec()),
                    Err(_) => (500, Vec::new()),
                }
            }
            ("DELETE", false) => {
                let _ = std::fs::remove_file(&file);
                (200, b"{}".to_vec())
            }
            _ => (405, Vec::new()),
        }
    };
    crate::passwords::off_main(false, work, move |(status, bytes)| {
        host.respond(&task, &url, status, "application/json");
        if host.live(&task) && !bytes.is_empty() {
            unsafe { task.didReceiveData(&NSData::with_bytes(&bytes)) };
        }
        host.finish(&task);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_pictures() {
        assert!(valid("s-1764370000-ab12"));
        assert!(!valid("../settings"));
        assert!(!valid(""));
        let kept = without_pictures(json!({ "messages": [{ "content": [
            { "type": "text", "text": "hi" },
            { "type": "image", "data": "AAAA", "mimeType": "image/png" }
        ] }] }));
        assert_eq!(kept["messages"][0]["content"][1]["data"], "");
        assert_eq!(kept["messages"][0]["content"][0]["text"], "hi");
    }

    #[test]
    fn newest_first() {
        let dir = std::env::temp_dir().join(format!("pw-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (id, at) in [("a", 1.0), ("b", 3.0), ("c", 2.0)] {
            std::fs::write(
                dir.join(format!("{id}.json")),
                json!({ "id": id, "title": id, "updated": at, "messages": [1, 2] }).to_string(),
            )
            .unwrap();
        }
        let l = list(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        let ids: Vec<&str> = l
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["b", "c", "a"]);
        assert_eq!(l[0]["count"], 2);
    }
}

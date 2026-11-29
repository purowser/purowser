//! Network capture and interception (D-14): what a session's proxy saw, and the rules that hold, change, drop
//! or answer requests.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::{ActionId, PageId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Header {
    pub name: String,
    pub value: String,
}

impl Header {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// A request or response body as captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Body {
    /// Bytes as sent, also when only the first part was kept.
    pub size: u64,
    /// The kept part as UTF-8 text, when it is text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The kept part in base64, when it isn't text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    /// Only the first `body_limit` bytes were kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExchangeState {
    /// Sent, no complete response yet.
    Pending,
    /// Waiting for `net.resolve` (an interception rule matched).
    Held,
    Done,
    Failed,
}

/// One request and its response, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExchangeSummary {
    pub id: u64,
    /// Start time, ms since the Unix epoch.
    pub ts: u64,
    /// `CONNECT` for a tunnel that wasn't decrypted (then `url` is `host:port`).
    pub method: String,
    pub url: String,
    pub state: ExchangeState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Response body bytes (bytes received, for a tunnel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The page that made the request, when it could be told (best effort: navigation URL, `Referer`, `Origin`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// The action of that page running when the request started (time window, D-10: not proof of causality).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<ActionId>,
    /// `Sec-Fetch-Dest`: `document`, `script`, `image`, `empty` (fetch / XHR), `websocket`…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Content visible to the proxy: plain HTTP, or HTTPS while decryption is on.
    pub decrypted: bool,
    /// What an interception rule did: `held`, `modified`, `dropped`, `fulfilled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// A WebSocket's traffic after the handshake.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WsStats {
    pub sent_frames: u64,
    pub received_frames: u64,
    pub sent_bytes: u64,
    pub received_bytes: u64,
    pub open: bool,
}

/// One request and its response in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exchange {
    #[serde(flatten)]
    pub summary: ExchangeSummary,
    /// Agents see secrets as placeholders naming their slot (D-39): every cookie (`⟦pw:cookie:<host>:<name>⟧`),
    /// `Authorization` and other credential headers (`⟦pw:header:<origin>:<name>⟧`), credential query values
    /// (`⟦pw:query:<origin>:<name>⟧`), known values anywhere else (bodies too), `act.fill_secret` values
    /// (`⟦pw:secret⟧`) and JWTs (`⟦pw:jwt⟧`). `net.replay` sends the originals; in a `Modification` of
    /// `net.replay` / `net.resolve`, a placeholder in its own slot to its own site is replaced by the live value,
    /// and any other use is `forbidden`.
    pub request_headers: Vec<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_body: Option<Body>,
    #[serde(default)]
    pub response_headers: Vec<Header>,
    /// Kept only while body capture is on (`net.config`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_body: Option<Body>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<WsStats>,
    /// The exchange this one replayed (`net.replay`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_of: Option<u64>,
}

/// A response made up by the proxy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mock {
    #[serde(default = "ok")]
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Instead of `body`, for binary content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
}

fn ok() -> u16 {
    200
}

/// Changes to a request before it is sent on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Modification {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Same scheme and host only (the connection is already open to that server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Replaces headers with these names (added when missing).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_headers: Vec<Header>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    /// Hold matching requests until `net.resolve` (or `hold_timeout_ms`, then they go on unchanged).
    Hold,
    /// Fail matching requests as if the network had dropped them.
    Drop,
    /// Answer matching requests without contacting the server.
    Fulfill(Mock),
    /// Change matching requests, then send them on.
    Modify(Modification),
}

/// Which requests a rule applies to, and what it does with them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    /// Glob on the full URL: `*` any run of characters, `?` one. Every URL when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Exact method (`POST`), case-insensitive. Every method when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    pub action: RuleAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RuleInfo {
    pub id: u64,
    #[serde(flatten)]
    pub rule: Rule,
}

/// What to do with a held request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Decision {
    /// Send it on, optionally changed.
    Continue(Modification),
    Drop,
    Fulfill(Mock),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_decisions_read_naturally() {
        let r: Rule = serde_json::from_value(serde_json::json!({
            "url": "https://api.example.com/*", "method": "POST",
            "action": {"type": "fulfill", "status": 503, "body": "down"}
        }))
        .unwrap();
        assert_eq!(r.method.as_deref(), Some("POST"));
        assert!(matches!(
            r.action,
            RuleAction::Fulfill(Mock { status: 503, .. })
        ));
        let d: Decision = serde_json::from_value(serde_json::json!({
            "type": "continue", "set_headers": [{"name": "X-Test", "value": "1"}]
        }))
        .unwrap();
        assert!(
            matches!(d, Decision::Continue(Modification { ref set_headers, .. }) if set_headers.len() == 1)
        );
        let hold: RuleAction = serde_json::from_value(serde_json::json!({"type": "hold"})).unwrap();
        assert_eq!(hold, RuleAction::Hold);
    }
}

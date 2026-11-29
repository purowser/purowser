//! Shared value types.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! id_type {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

id_type!(
    SessionId,
    PageId,
    AgentId,
    /// One action's id; events it caused carry it.
    ActionId,
    /// Opaque page-state token (D-27): changes when the page changes in a way that matters to the next action: an
    /// element that can be acted on, a heading or an alert came, went or changed (its text, its attributes, or those
    /// of an element around it), a form value or the focus changed, the address changed. Scrolling and changes away
    /// from such elements (a ticker in a paragraph) leave it as it was.
    StateToken,
);

/// A node in the latest semantic tree of a page (D-26: stable while the node lives).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct NodeRef(pub u32);

/// Who a page belongs to (D-29).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Human,
    Agent(AgentId),
}

// Fields any mutating call may carry (flattened into its params; a doc comment here would leak into theirs).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CallMeta {
    /// Idempotency key (D-28): a repeated call with the same key returns the first result instead of acting twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Fail with `stale_state` instead of acting if the page changed since this token (D-27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_state: Option<StateToken>,
}

/// What an action aims at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// From a tree of the page. A ref names one element for the tab's life: one from before the page navigated,
    /// reloaded or went back names nothing now and is refused (`ref_stale`), never another element.
    Ref(NodeRef),
    /// CSS pixels in the viewport.
    Point([f64; 2]),
    /// Fallback; resolved to a ref, which the result reports.
    Selector(String),
}

/// A large value kept on the server and read in bounded chunks (`blob.read`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlobRef {
    pub blob: String,
    pub bytes: u64,
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// One entry of the event stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    /// Monotonic per session; `events.subscribe {since}` resumes from it.
    pub seq: u64,
    /// Unix milliseconds.
    pub ts: u64,
    /// `page.nav`, `dialog.open`, `action.done`, …
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<ActionId>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

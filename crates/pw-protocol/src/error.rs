//! Error model: `{code, message, data: {kind, ...}}`. Clients branch on `kind`; `code` exists for JSON-RPC tooling.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The method or an option isn't available on this platform / mode; `data.capability` names it.
    Unsupported,
    /// The page belongs to someone else and no consent was given.
    Forbidden,
    /// The human took over this page; actions resume when they hand it back.
    PausedByUser,
    /// `expect_state` didn't match; `data` carries the current state token and a tree delta.
    StaleState,
    RefNotFound,
    /// The ref existed but its node is gone or changed identity.
    RefStale,
    /// Invisible, disabled, covered or moving; `data.reason` says which, `data.over` what covers it.
    NotActionable,
    Timeout,
    /// A load failed before its page came (no such host, refused, the connection lost): the message has WebKit's
    /// reason, `data.url` the address. Also a download that failed.
    NavFailed,
    EngineCrashed,
    LimitExceeded,
    SessionLocked,
    InvalidRequest,
    /// A script (`script.run`) threw or broke a rule; `data` has `line`, `column`, `stack`, `logs`.
    ScriptFailed,
    /// A CAPTCHA or 2FA check on this page is with the challenge handler; actions resume after `challenge.done`.
    ChallengePending,
    /// A click on a button that sends, posts, buys or deletes, held: `data.preview` says what would go out,
    /// `data.confirm` is the key to click again with (`confirm`) once that matches the task.
    NeedsConfirmation,
    /// The page didn't answer: its scripts are stuck, or its process is paused. `page.reload` restarts it.
    Unresponsive,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 17] = [
        Self::Unsupported,
        Self::Forbidden,
        Self::PausedByUser,
        Self::StaleState,
        Self::RefNotFound,
        Self::RefStale,
        Self::NotActionable,
        Self::Timeout,
        Self::NavFailed,
        Self::EngineCrashed,
        Self::LimitExceeded,
        Self::SessionLocked,
        Self::InvalidRequest,
        Self::ScriptFailed,
        Self::ChallengePending,
        Self::NeedsConfirmation,
        Self::Unresponsive,
    ];

    /// Stable numeric codes: JSON-RPC's own where one fits, the implementation-defined range otherwise.
    pub fn code(self) -> i32 {
        match self {
            Self::InvalidRequest => -32600,
            Self::Unsupported => -32601,
            Self::Forbidden => -32001,
            Self::PausedByUser => -32002,
            Self::StaleState => -32003,
            Self::RefNotFound => -32004,
            Self::RefStale => -32005,
            Self::NotActionable => -32006,
            Self::Timeout => -32007,
            Self::NavFailed => -32008,
            Self::EngineCrashed => -32009,
            Self::LimitExceeded => -32010,
            Self::SessionLocked => -32011,
            Self::ScriptFailed => -32012,
            Self::ChallengePending => -32013,
            Self::NeedsConfirmation => -32014,
            Self::Unresponsive => -32015,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorData {
    pub kind: ErrorKind,
    /// Kind-specific details (`capability`, `state`, `reason`, …).
    #[serde(flatten)]
    pub detail: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RpcError {
    pub code: i32,
    /// English, for humans and logs; never parsed.
    pub message: String,
    pub data: ErrorData,
}

impl RpcError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            code: kind.code(),
            message: message.into(),
            data: ErrorData {
                kind,
                detail: Map::new(),
            },
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.data.detail.insert(key.to_owned(), value.into());
        self
    }

    pub fn kind(&self) -> ErrorKind {
        self.data.kind
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.data.kind, self.message)
    }
}

impl std::error::Error for RpcError {}

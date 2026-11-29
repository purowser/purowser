//! Scripts (D-18, D-19): an agent's JavaScript program runs in `purowser-script`, a worker process with
//! QuickJS-ng under memory and time limits and an OS sandbox (no files, network or processes). It reaches the
//! browser only by sending protocol calls to its host over its pipes; the host runs them as the agent that started
//! the script, with the same checks as any client's call.
//!
//! This is the message format between host and worker: one JSON object per line.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The worker binary's name (next to the app binary in the bundle).
pub const WORKER: &str = "purowser-script";

/// Host → worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToWorker {
    /// First message: what to run, within which limits.
    Start {
        source: String,
        #[serde(default)]
        args: Value,
        timeout_ms: u64,
        memory_mb: u32,
        /// Nothing but the language and `args` (a workflow's expectations): no prelude, no way to call the
        /// host or wait. `source` is the body of an async function whose returned value (a JSON text) is the result.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bare: bool,
    },
    /// The answer to call `id`: `result`, or `error` (a protocol error object).
    Reply {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<Value>,
    },
}

/// Worker → host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromWorker {
    /// A protocol call the script makes.
    Call {
        id: u64,
        method: String,
        params: Value,
    },
    Log {
        line: String,
    },
    /// Finished; `result` is what the script passed to `result()`.
    Done {
        result: Value,
    },
    /// An uncaught error (or a limit) stopped it.
    Failed {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stack: Option<String>,
    },
}

/// `(line, column)` in the script of the innermost stack frame that is in it, from a QuickJS stack
/// (`at f (eval_script:83:7)`). What QuickJS runs has `offset` lines (prelude, wrapper) before the script.
pub fn position(stack: &str, offset: u32) -> Option<(u32, u32)> {
    stack.split("eval_script:").skip(1).find_map(|frame| {
        let mut parts = frame.split(|c: char| !c.is_ascii_digit());
        let line: u32 = parts.next()?.parse().ok()?;
        let column: u32 = parts.next()?.parse().ok()?;
        Some((line.checked_sub(offset).filter(|l| *l > 0)?, column))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let m = FromWorker::Call {
            id: 3,
            method: "page.open".into(),
            params: serde_json::json!({"url": "https://a.test"}),
        };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.starts_with(r#"{"t":"call""#), "{s}");
        assert_eq!(serde_json::from_str::<FromWorker>(&s).unwrap(), m);
    }

    #[test]
    fn positions_are_in_the_script_lines() {
        let stack =
            "    at PurowserError (eval_script:12:7)\n    at <anonymous> (eval_script:104:9)\n";
        assert_eq!(position(stack, 100), Some((4, 9)), "prelude frames skipped");
        assert_eq!(position("no frames", 100), None);
    }
}

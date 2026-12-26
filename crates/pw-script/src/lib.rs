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

/// A line on either worker pipe, independent of the script's JavaScript heap.
pub const MESSAGE_BYTES: u64 = 17 << 20;

/// What a script gives a call or gets from one, and its result, at most, as JSON: a line over `MESSAGE_BYTES` would end
/// the script.
pub const GIVEN_BYTES: usize = 16 << 20;

/// What a script's log holds.
pub const LOG_BYTES: usize = 256 << 10;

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

/// What an error says. The engine's binding gives none when there is half of a character in it (`pw_protocol::js`); as
/// JSON it can be read.
pub fn message(e: &rquickjs::Exception<'_>) -> Option<String> {
    e.message().or_else(|| {
        let said: rquickjs::Value = e.get("message").ok()?;
        let json = e.ctx().json_stringify(said).ok()??.to_string().ok()?;
        pw_protocol::js::from_js(&json).ok()
    })
}

/// How long a workflow's `transform` step may run, and how much memory it may use.
pub const TRANSFORM_MS: u64 = 1_000;
pub const TRANSFORM_MB: usize = 32;

/// Runs a workflow's `transform` step: `code`, the body of a function of `inputs` (JSON), in a QuickJS runtime of its
/// own made for this call alone. It has the language and nothing else (no browser, no protocol calls, no host
/// functions), at most `TRANSFORM_MS` and `TRANSFORM_MB`. Returns what the function returned, as JSON (`null` for
/// nothing), or why it failed.
pub fn transform(code: &str, inputs: &str) -> Result<String, String> {
    use rquickjs::{CatchResultExt, CaughtError, Context, Runtime};
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(TRANSFORM_MB * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(TRANSFORM_MS);
    rt.set_interrupt_handler(Some(Box::new(move || std::time::Instant::now() > deadline)));
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    ctx.with(|ctx| {
        ctx.globals()
            .set("__inputs", inputs)
            .map_err(|e| e.to_string())?;
        let program = format!(
            "(() => {{ const inputs = JSON.parse(__inputs); delete globalThis.__inputs; \
             const out = (function (inputs) {{ 'use strict';\n{code}\n}})(inputs); \
             if (out && typeof out.then === 'function') throw new Error('transform code must not be async'); \
             const json = JSON.stringify(out); return json === undefined ? 'null' : json; }})()"
        );
        let out: rquickjs::Result<String> = ctx.eval(program);
        out.catch(&ctx).map_err(|e| {
            let late = std::time::Instant::now() > deadline;
            match e {
                _ if late => format!("it ran out of time ({TRANSFORM_MS} ms)"),
                CaughtError::Exception(x) => message(&x).unwrap_or_else(|| "an error".into()),
                CaughtError::Value(v) => v
                    .as_string()
                    .and_then(|s| s.to_string().ok())
                    .unwrap_or_else(|| "a value was thrown".into()),
                CaughtError::Error(e) => e.to_string(),
            }
        })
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

    #[test]
    fn a_transform_computes_from_its_inputs_alone() {
        let out = super::transform(
            "const [h, m, s] = inputs.d.split(':').map(Number); return { secs: h * 3600 + m * 60 + s, views: Number(inputs.v.replace(/\\D/g, '')), none: inputs.x ?? null };",
            r#"{"d": "1:02:03", "v": "12,345 views"}"#,
        );
        assert_eq!(out.unwrap(), r#"{"secs":3723,"views":12345,"none":null}"#);
        assert_eq!(super::transform("", "{}").unwrap(), "null");
        // Nothing of the browser's is there.
        let reach = super::transform(
            "return [typeof __pw_call, typeof browser, typeof fetch, typeof require, typeof __inputs];",
            "{}",
        );
        assert_eq!(
            reach.unwrap(),
            r#"["undefined","undefined","undefined","undefined","undefined"]"#
        );
        assert!(
            super::transform("throw new Error('no title')", "{}")
                .unwrap_err()
                .contains("no title")
        );
        assert!(
            super::transform("while (true) {}", "{}")
                .unwrap_err()
                .contains("ran out of time")
        );
        assert!(
            super::transform(
                "const a = []; for (;;) a.push(new Array(1e6).fill(1));",
                "{}"
            )
            .is_err()
        );
        assert!(
            super::transform("return (async () => 1)()", "{}")
                .unwrap_err()
                .contains("async")
        );
    }

    #[test]
    fn half_of_a_character_in_an_error_is_no_reason_to_say_nothing() {
        let error = |code: &str| transform(code, "{}").unwrap_err();
        assert_eq!(error("throw new Error('Whole 😀');"), "Whole 😀");
        assert_eq!(
            error("throw new Error('Half ' + '😀'[0]);"),
            "Half \u{fffd}"
        );
        assert_eq!(error("throw new Error();"), "");
    }
}

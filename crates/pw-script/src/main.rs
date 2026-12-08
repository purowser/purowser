//! `purowser-script`: runs one script for its host (see the crate docs). Reads `Start` from stdin, locks itself into
//! the OS sandbox, then runs the script; its protocol calls go out on stdout and their replies come in on stdin.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pw_script::{FromWorker, ToWorker, position};
use rquickjs::prelude::Async;
use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, CaughtError, Function, Promise};
use tokio::sync::oneshot;

const PRELUDE: &str = include_str!("prelude.js");

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<String>>>>;

fn send(m: &FromWorker) {
    let line = serde_json::to_string(m).expect("message serializes");
    let mut out = std::io::stdout().lock();
    // The host is gone if this fails; the script then fails on its next call.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn failed(message: impl Into<String>) -> FromWorker {
    FromWorker::Failed {
        message: message.into(),
        line: None,
        column: None,
        stack: None,
    }
}

/// No files, network, or processes from here on (D-19). Pipes opened before stay usable.
#[cfg(target_os = "macos")]
fn sandbox() -> Result<(), String> {
    unsafe extern "C" {
        fn sandbox_init(
            profile: *const std::ffi::c_char,
            flags: u64,
            errorbuf: *mut *mut std::ffi::c_char,
        ) -> i32;
    }
    const PROFILE: &std::ffi::CStr = c"(version 1)
(deny default)
(allow signal (target self))
(allow process-info* (target self))
(allow sysctl-read)
(allow file-write-data (literal \"/dev/null\"))";
    let mut err = std::ptr::null_mut();
    let rc = unsafe { sandbox_init(PROFILE.as_ptr(), 0, &mut err) };
    if rc == 0 {
        Ok(())
    } else {
        Err(unsafe { std::ffi::CStr::from_ptr(err) }
            .to_string_lossy()
            .into_owned())
    }
}

/// Not yet on other platforms (Linux: landlock + seccomp with the Linux host): refuse to run unsandboxed.
#[cfg(not(target_os = "macos"))]
fn sandbox() -> Result<(), String> {
    Err("no script sandbox on this platform yet".into())
}

fn main() {
    // The browser takes SIGTERM itself and so has it ignored, and what a process ignores stays ignored in the
    // processes it starts: a worker left behind could only be ended with SIGKILL.
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_DFL) };
    let mut stdin = std::io::stdin().lock();
    let mut first = String::new();
    if stdin.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let Ok(ToWorker::Start {
        source,
        args,
        timeout_ms,
        memory_mb,
        bare,
    }) = serde_json::from_str(&first)
    else {
        send(&failed("the worker expected a start message"));
        return;
    };
    drop(stdin);
    if let Err(e) = sandbox() {
        send(&failed(format!(
            "the script sandbox could not be set up: {e}"
        )));
        return;
    }

    // Replies arrive on stdin, matched to the waiting calls by id.
    let pending: Pending = Default::default();
    let p = pending.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(ToWorker::Reply { id, result, error }) = serde_json::from_str(&line) {
                let reply = match error {
                    Some(e) => serde_json::json!({ "error": e }),
                    None => serde_json::json!({ "result": result.unwrap_or_default() }),
                };
                if let Some(tx) = p.lock().unwrap().remove(&id) {
                    let _ = tx.send(reply.to_string());
                }
            }
        }
        // The host went away (it quit, or was ended): nothing will answer and no one reads the outcome. A worker
        // that went on until its script's time was up outlived its browser by hours.
        p.lock().unwrap().clear();
        std::process::exit(0);
    });

    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let outcome = tokio.block_on(run(source, args, timeout_ms, memory_mb, bare, pending));
    send(&outcome);
}

async fn run(
    source: String,
    args: serde_json::Value,
    timeout_ms: u64,
    memory_mb: u32,
    bare: bool,
    pending: Pending,
) -> FromWorker {
    let rt = match AsyncRuntime::new() {
        Ok(rt) => rt,
        Err(e) => return failed(e.to_string()),
    };
    rt.set_memory_limit(memory_mb as usize * 1024 * 1024).await;
    rt.set_max_stack_size(1024 * 1024).await;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)))
        .await;
    let ctx = match AsyncContext::full(&rt).await {
        Ok(c) => c,
        Err(e) => return failed(e.to_string()),
    };
    let next_id = Arc::new(std::sync::atomic::AtomicU64::new(1));
    ctx.async_with(async move |ctx| {
        let setup = (|| {
            let g = ctx.globals();
            if bare {
                // The language and `args`, nothing else.
                g.set("args", ctx.json_parse(serde_json::to_string(&args).unwrap_or_else(|_| "null".into()))?)?;
                return Ok::<_, rquickjs::Error>(());
            }
            let (pending, next_id) = (pending.clone(), next_id.clone());
            g.set(
                "__pw_call",
                Function::new(ctx.clone(), Async(move |method: String, params: String| {
                    let (pending, next_id) = (pending.clone(), next_id.clone());
                    async move {
                        let id = next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let (tx, rx) = oneshot::channel();
                        pending.lock().unwrap().insert(id, tx);
                        let params = serde_json::from_str(&params).unwrap_or_default();
                        send(&FromWorker::Call { id, method, params });
                        rx.await.unwrap_or_else(|_| {
                            r#"{"error":{"message":"the browser went away","data":{"kind":"engine_crashed"}}}"#.into()
                        })
                    }
                }))?,
            )?;
            g.set("__pw_log", Function::new(ctx.clone(), |line: String| send(&FromWorker::Log { line }))?)?;
            // A workflow's `transform` step: its code in a runtime of its own, with nothing but the language.
            g.set(
                "__pw_transform",
                Function::new(ctx.clone(), |code: String, inputs: String| {
                    match pw_script::transform(&code, &inputs) {
                        Ok(json) => serde_json::json!({ "ok": json }).to_string(),
                        Err(why) => serde_json::json!({ "error": why }).to_string(),
                    }
                })?,
            )?;
            // A plain wait (a site's `Retry-After`), at most 10 s: the worker does nothing else meanwhile.
            g.set(
                "__pw_sleep",
                Function::new(ctx.clone(), |ms: f64| {
                    std::thread::sleep(Duration::from_millis(ms.clamp(0.0, 10_000.0) as u64))
                })?,
            )?;
            g.set("args", ctx.json_parse(serde_json::to_string(&args).unwrap_or_else(|_| "null".into()))?)?;
            Ok::<_, rquickjs::Error>(())
        })();
        if let Err(e) = setup {
            return failed(format!("prelude: {e}"));
        }
        // One program: the prelude, then the script in an async wrapper (top-level `await`). Stack lines up to
        // `offset` aren't the script's.
        let (head, tail) = if bare {
            ("(async () => {\n".to_string(), "\n})().then((r) => typeof r === 'string' ? r : 'null')")
        } else {
            (format!("{PRELUDE}\n(async () => {{\n"), "\n})().then(() => __pw_result())")
        };
        let offset = head.matches('\n').count() as u32;
        let program = format!("{head}{source}{tail}");
        let outcome = async {
            let promise: Promise = ctx.eval(program)?;
            promise.into_future::<String>().await
        }
        .await
        .catch(&ctx);
        match outcome {
            Ok(json) => FromWorker::Done {
                result: serde_json::from_str(&json).unwrap_or_default(),
            },
            Err(CaughtError::Exception(e)) => {
                let stack = e.stack();
                let (line, column) = stack.as_deref().and_then(|s| position(s, offset)).unzip();
                let mut message = e.message().unwrap_or_else(|| "error".into());
                if Instant::now() > deadline {
                    message = format!("the script ran out of time ({message})");
                }
                FromWorker::Failed { message, line, column, stack }
            }
            // Out of memory with no room left even for the error: the engine throws `null` then. (At the limit on
            // a large allocation there is room, and the error comes with its message and line as any other.)
            Err(CaughtError::Value(v)) if v.is_null() => failed(format!(
                "out of memory (the script's limit is {memory_mb} MB), or the script threw null"
            )),
            Err(CaughtError::Value(v)) => {
                let message = v
                    .as_string()
                    .and_then(|s| s.to_string().ok())
                    // Anything else thrown, as the script would write it.
                    .or_else(|| {
                        ctx.json_stringify(v.clone())
                            .ok()
                            .flatten()
                            .and_then(|s| s.to_string().ok())
                            .map(|s| format!("thrown: {s}"))
                    })
                    .unwrap_or_else(|| "thrown: a value that can't be shown".to_string());
                failed(message)
            }
            Err(CaughtError::Error(e)) => {
                let message = if Instant::now() > deadline {
                    "the script ran out of time".to_string()
                } else {
                    e.to_string()
                };
                failed(message)
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::PRELUDE;
    use rquickjs::{CatchResultExt, CaughtError, Context, Promise, Runtime};

    /// `script` after the prelude, with a stand-in browser that records every call and answers it from `answers`
    /// (a JS object: method → result). The script's result (or its error message), and `[calls, sleeps]` as JSON.
    fn run(script: &str, answers: &str) -> (Result<String, String>, String) {
        let rt = Runtime::new().unwrap();
        let ctx = Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            ctx.eval::<(), _>(format!(
                r#"globalThis.__calls = []; globalThis.__slept = [];
                const __answers = {answers};
                globalThis.__pw_call = async (method, params) => {{
                    __calls.push([method, JSON.parse(params)]);
                    const r = __answers[method];
                    return JSON.stringify(r === undefined
                        ? {{ error: {{ message: 'no ' + method, data: {{ kind: 'invalid_request' }} }} }}
                        : {{ result: r }});
                }};
                globalThis.__pw_log = () => {{}};
                globalThis.__pw_sleep = ms => {{ __slept.push(ms); }};"#
            ))
            .unwrap();
            let program = format!("{PRELUDE}\n(async () => {{\n{script}\n}})().then(() => __pw_result())");
            let out = ctx
                .eval::<Promise, _>(program)
                .and_then(|p| p.finish::<String>())
                .catch(&ctx)
                .map_err(|e| match e {
                    CaughtError::Exception(x) => x.message().unwrap_or_default(),
                    e => e.to_string(),
                });
            let seen: String = ctx.eval("JSON.stringify([__calls, __slept])").unwrap();
            (out, seen)
        })
    }

    const PAGE: &str = r#"{
        "page.open": { page: "p1.1" },
        "page.list": { pages: [{ page: "p1.1", url: "https://example.com/", title: "Example" }] },
        "tree.view": { nodes: [{ ref: 7, role: "button", name: "Send" }] },
        "act.click": { state: "s:1" },
        "wait.text": { waited_ms: 1 },
    }"#;

    #[test]
    fn a_found_node_acts_by_itself_and_still_prints_as_the_view_gave_it() {
        let (out, seen) = run(
            "const p = await browser.open('https://example.com/');\n\
             const b = await p.find('button', 'Send');\n\
             await b.click();\n\
             const all = await p.findAll('button');\n\
             await all[0].click({ confirm: 'k' });\n\
             result(b);",
            PAGE,
        );
        assert_eq!(out.unwrap(), r#"{"ref":7,"role":"button","name":"Send"}"#);
        assert!(
            seen.contains(r#"["act.click",{"page":"p1.1","target":{"ref":7}}]"#),
            "{seen}"
        );
        assert!(
            seen.contains(r#"["act.click",{"page":"p1.1","target":{"ref":7},"confirm":"k"}]"#),
            "{seen}"
        );
    }

    #[test]
    fn a_ref_as_a_view_writes_it_is_a_ref() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             await p.click({ ref: '27' });\n\
             await p.click({ ref: '[28]' });\n\
             await p.click({ ref: 'Send' });",
            PAGE,
        );
        assert!(
            seen.contains(r#"{"ref":27}"#) && seen.contains(r#"{"ref":28}"#),
            "{seen}"
        );
        assert!(out.unwrap_err().contains("is no ref number"));
    }

    #[test]
    fn wait_for_a_number_is_a_bounded_plain_wait() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             await p.waitFor(500);\n\
             await p.waitFor(99999);\n\
             await p.waitFor('Done');",
            PAGE,
        );
        out.unwrap();
        assert!(seen.ends_with("[500,10000]]"), "{seen}");
        assert_eq!(seen.matches("wait.text").count(), 1, "{seen}");
    }

    #[test]
    fn the_address_reads_with_or_without_the_call_and_says_so_unawaited() {
        let (out, _) = run(
            "const p = browser.page('p1.1');\n\
             result([await p.url, await p.url(), await p.title]);",
            PAGE,
        );
        assert_eq!(
            out.unwrap(),
            r#"["https://example.com/","https://example.com/","Example"]"#
        );
        let (out, _) = run("const p = browser.page('p1.1');\nlog(`at ${p.url}`);", PAGE);
        assert!(out.unwrap_err().contains("await page.url()"));
        let (out, _) = run("result(browser.page('p1.1').url);", PAGE);
        assert!(out.unwrap_err().contains("await page.url()"));
    }

    #[test]
    fn browser_call_with_a_tool_name_names_the_method() {
        let (out, _) = run(
            "await browser.call('click', { page: 'p1.1', ref: 7 });",
            PAGE,
        );
        let why = out.unwrap_err();
        assert!(why.contains(r#""click" is "act.click""#), "{why}");
        let (out, seen) = run(
            "result(await browser.call('act.click', { page: 'p1.1', target: { ref: 7 } }));",
            PAGE,
        );
        assert_eq!(out.unwrap(), r#"{"state":"s:1"}"#);
        assert!(seen.contains("act.click"), "{seen}");
    }
}

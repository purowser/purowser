//! `purowser-script`: runs one script for its host (see the crate docs). Reads `Start` from stdin, locks itself into
//! the OS sandbox, then runs the script; its protocol calls go out on stdout and their replies come in on stdin.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pw_protocol::js::from_js;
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
    match pw_protocol::envelope::read_limited(&mut stdin, &mut first, pw_script::MESSAGE_BYTES) {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => return send(&failed(format!("worker start: {e}"))),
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
    drop(first);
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
        let mut stdin = std::io::stdin().lock();
        let mut line = String::new();
        loop {
            match pw_protocol::envelope::read_limited(
                &mut stdin,
                &mut line,
                pw_script::MESSAGE_BYTES,
            ) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    send(&failed(format!("worker reply: {e}")));
                    break;
                }
            }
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

/// Why `json` can't go to the browser: there is too much of it.
fn too_much(what: &str, json: &str) -> Option<String> {
    let mb = |bytes: usize| bytes.div_ceil(1 << 20);
    (json.len() > pw_script::GIVEN_BYTES).then(|| {
        format!(
            "{what} was given {} MB, and it takes at most {}: give it in parts",
            mb(json.len()),
            mb(pw_script::GIVEN_BYTES)
        )
    })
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
                        if let Some(why) = too_much(&method, &params) {
                            let error = serde_json::json!({ "message": why, "data": { "kind": "limit_exceeded" } });
                            return serde_json::json!({ "error": error }).to_string();
                        }
                        let id = next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let (tx, rx) = oneshot::channel();
                        pending.lock().unwrap().insert(id, tx);
                        let params = from_js(&params).unwrap_or_default();
                        send(&FromWorker::Call { id, method, params });
                        rx.await.unwrap_or_else(|_| {
                            r#"{"error":{"message":"the browser went away","data":{"kind":"engine_crashed"}}}"#.into()
                        })
                    }
                }))?,
            )?;
            g.set(
                "__pw_log",
                Function::new(ctx.clone(), |mut line: String| {
                    // (The host says that it is cut: this is more than it keeps.)
                    line.truncate(line.floor_char_boundary(pw_script::LOG_BYTES + 4));
                    send(&FromWorker::Log { line })
                })?,
            )?;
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
            // A timeout's wait: the script goes on meanwhile (its calls are answered). The script's time ends it like
            // anything else the script waits for (below).
            g.set(
                "__pw_wait",
                Function::new(ctx.clone(), Async(|ms: f64| async move {
                    tokio::time::sleep(Duration::from_millis(ms.clamp(0.0, 86_400_000.0) as u64)).await;
                })),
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
        let script = async {
            let promise: Promise = ctx.eval(program)?;
            promise.into_future::<String>().await
        };
        // The interrupt handler ends a script that computes past its time; one that waits past it (a timeout, an
        // answer from the browser) ends here.
        let outcome = tokio::select! {
            outcome = script => outcome.catch(&ctx),
            _ = tokio::time::sleep_until(deadline.into()) => return failed("the script ran out of time"),
        };
        match outcome {
            Ok(json) => match too_much("result", &json) {
                Some(why) => failed(format!("{why}, or into a file (`browser.save`)")),
                None => FromWorker::Done {
                    result: from_js(&json).unwrap_or_default(),
                },
            },
            Err(CaughtError::Exception(e)) => {
                let stack = e.stack();
                let (line, column) = stack.as_deref().and_then(|s| position(s, offset)).unzip();
                let mut message = pw_script::message(&e).unwrap_or_else(|| "error".into());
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
    /// (a JS object: method → result, or a function of the call's params giving it; `{ __error: kind }` fails the
    /// call). The script's result (or its error message), and `[calls, sleeps, timeout waits, log lines]` as JSON.
    fn run(script: &str, answers: &str) -> (Result<String, String>, String) {
        run_within(script, answers, 0)
    }

    /// The same with `memory_mb` for the script (0: all it takes).
    fn run_within(
        script: &str,
        answers: &str,
        memory_mb: usize,
    ) -> (Result<String, String>, String) {
        let rt = Runtime::new().unwrap();
        rt.set_memory_limit(memory_mb * 1024 * 1024);
        let ctx = Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            ctx.eval::<(), _>(format!(
                r#"globalThis.__calls = []; globalThis.__slept = []; globalThis.__waited = []; globalThis.__logs = [];
                const __answers = {answers};
                globalThis.__pw_call = async (method, params) => {{
                    __calls.push([method, JSON.parse(params)]);
                    const a = __answers[method];
                    const r = typeof a === 'function' ? a(JSON.parse(params)) : a;
                    if (r && r.__error) return JSON.stringify({{ error: {{ message: r.__error, data: {{ kind: r.__error }} }} }});
                    return JSON.stringify(r === undefined
                        ? {{ error: {{ message: 'no ' + method, data: {{ kind: 'invalid_request' }} }} }}
                        : {{ result: r }});
                }};
                globalThis.__pw_log = line => {{ __logs.push(line); }};
                globalThis.__pw_sleep = ms => {{ __slept.push(ms); }};
                globalThis.__pw_wait = async ms => {{ __waited.push(ms); }};"#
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
            let seen: String = ctx.eval("JSON.stringify([__calls, __slept, __waited, __logs])").unwrap();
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

    /// Of several alike the one that is left may be another row's: it is pressed only when its address says that it is the one
    /// seen. One that was alone of its kind is found again.
    #[test]
    fn one_of_several_alike_is_not_taken_for_the_one_that_is_left() {
        // The page is drawn anew after the first view: rows two and three are gone, and the refs with them.
        let press = |script: &str| {
            let (out, seen) = run(
                &format!("const p = browser.page('p1.1');\n{script}"),
                r#"(() => {
                    const row = (ref, n) => [
                        { ref, role: "button", name: "Delete" },
                        { ref: ref + 1, role: "link", name: "Open", url: `https://example.com/${n}` },
                    ];
                    const views = [
                        [...row(1, 1), ...row(3, 2), ...row(5, 3), { ref: 9, role: "button", name: "Next" }],
                        [...row(11, 1), { ref: 19, role: "button", name: "Next" }],
                    ];
                    let drawn = 0;
                    globalThis.redraw = () => { drawn = 1; };
                    return {
                        "page.list": { pages: [{ page: "p1.1", url: "https://example.com/" }] },
                        "tree.view": p => ({
                            state: `s:doc.${drawn}`,
                            nodes: views[drawn].filter(n => !p.find || n.name === p.find || n.ref === Number(p.find)).map(n => ({ ...n })),
                        }),
                        "act.click": p => (p.target.ref < 10 ? { __error: "ref_stale" } : { state: "s:1" }),
                    };
                })()"#,
            );
            let pressed: Vec<String> = seen
                .match_indices(r#"["act.click",{"page":"p1.1","target":{"ref":1"#)
                .map(|(at, m)| seen[at + m.len()..].split('}').next().unwrap().into())
                // (The first view's own ref 1.)
                .filter(|r: &String| !r.is_empty())
                .collect();
            (out.map_err(|_| ()).err().is_some(), pressed)
        };
        for (what, script, pressed) in [
            (
                "the only one",
                "const v = await p.view(); redraw(); await p.click(v.nodes[6]);",
                Some("9"),
            ),
            (
                "a row's button",
                "const v = await p.view(); redraw(); await p.click(v.nodes[2]);",
                None,
            ),
            (
                "the first row's too",
                "const v = await p.view(); redraw(); await p.click(v.nodes[0].ref);",
                None,
            ),
            (
                "one by findAll",
                "const v = await p.findAll('button', 'Delete'); redraw(); await v[1].click();",
                None,
            ),
            (
                "a link by its address",
                "const v = await p.view(); redraw(); await p.click(v.nodes[1]);",
                Some("2"),
            ),
            (
                "a link that is gone",
                "const v = await p.view(); redraw(); await p.click(v.nodes[3]);",
                None,
            ),
            (
                "seen in a part of the page alone",
                "const v = await p.view({find: '3'}); redraw(); await p.click(v.nodes[0]);",
                None,
            ),
            (
                "seen among some, then by a part of the page",
                "await p.view(); const v = await p.view({find: 'Next'}); redraw(); await p.click(v.nodes[0]);",
                Some("9"),
            ),
        ] {
            let (failed, got) = press(script);
            assert_eq!(got.first().map(String::as_str), pressed, "{what}");
            assert_eq!(failed, pressed.is_none(), "{what}");
        }
    }

    /// A cut body and a list with nothing to read in it say so in the log, once; a whole body and a list with requests say
    /// nothing.
    #[test]
    fn what_a_networks_answer_leaves_out_is_said() {
        let logs = |answers: &str| {
            let (out, seen) = run(
                "await browser.call('net.send', {url: 'https://example.com/a.json'});\n\
                 await browser.call('net.list', {}); await browser.call('net.list', {page: 'p1.1'});",
                answers,
            );
            out.unwrap();
            let seen: serde_json::Value = serde_json::from_str(&seen).unwrap();
            seen[3].as_array().unwrap().clone()
        };
        let said = logs(
            r#"{ "net.send": { response_body: { size: 3293238, text: "abc", truncated: true } },
                 "net.list": { exchanges: [{ method: "CONNECT", decrypted: false }], next: 1 } }"#,
        );
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(
            said[0]
                .as_str()
                .unwrap()
                .contains("first part of 3293238 bytes"),
            "{said:?}"
        );
        assert!(said[1].as_str().unwrap().contains("net.watch"), "{said:?}");
        let said = logs(
            r#"{ "net.send": { response_body: { size: 3, text: "abc" } },
                 "net.list": { exchanges: [{ method: "GET", decrypted: true }, { method: "CONNECT", decrypted: false }], next: 2 } }"#,
        );
        assert!(said.is_empty(), "{said:?}");
        let said = logs(
            r#"{ "net.send": {}, "net.list": { exchanges: [], next: 0, watching: ["p1.1"] } }"#,
        );
        assert!(said.is_empty(), "{said:?}");
    }

    /// What a script remembers of the elements it saw is bounded: one that goes through hundreds of pages in a tab, each with
    /// a thousand links, keeps to a script's memory.
    #[test]
    fn a_script_that_views_many_pages_keeps_to_its_memory() {
        let (out, _) = run_within(
            "const p = browser.page('p1.1'); let seen = 0;\n\
             for (let i = 0; i < 300; i++) seen += (await p.view({budget_bytes: 0})).nodes.length;\n\
             result(seen);",
            r#"{
                "page.list": { pages: [{ page: "p1.1", url: "https://example.com/", title: "Example" }] },
                "tree.view": () => {
                    globalThis.__calls = [];
                    const n = globalThis.__n = (globalThis.__n || 0) + 1;
                    return { state: `s:doc${n}.1.1`, nodes: Array.from({ length: 1000 }, (_, i) => ({
                        ref: n * 1000 + i, role: "link", name: `The title of story number ${n * 1000 + i}`,
                        url: `https://example.com/stories/${n * 1000 + i}`,
                    })) };
                },
            }"#,
            64,
        );
        assert_eq!(out.unwrap(), "300000");
    }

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
            seen.contains(r#"["act.click",{"confirm":"k","page":"p1.1","target":{"ref":7}}]"#),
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
        assert!(seen.ends_with("[500,10000],[],[]]"), "{seen}");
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
        for (name, said) in [
            ("network_settings", r#"is "net.config""#),
            ("run_workflow", "is called as a tool, outside of scripts"),
            ("press_it", "is none"),
        ] {
            let why = run(&format!("await browser.call('{name}');"), PAGE)
                .0
                .unwrap_err();
            assert!(why.contains(&format!("\"{name}\" {said}")), "{why}");
        }
        let (out, seen) = run(
            "result(await browser.call('act.click', { page: 'p1.1', target: { ref: 7 } }));",
            PAGE,
        );
        assert_eq!(out.unwrap(), r#"{"state":"s:1"}"#);
        assert!(seen.contains("act.click"), "{seen}");
    }

    /// A calendar page whose lists load the page again: before the year is picked, the kind list is "Showing: 94"
    /// [199]; after it, the page has new refs and the list is "Showing: 91" [729]. `extra` adds nodes to the page as
    /// it is after; `origin` is where the page is after.
    fn calendar(extra: &str, origin: &str) -> String {
        format!(
            r#"(() => {{
            let after = false;
            const before = [
                {{ ref: 199, role: "combobox", name: "Showing: 94", key: "id:hol", state: {{ visible: true }} }},
                {{ ref: 200, role: "combobox", name: "For:", key: "id:year", state: {{ visible: true }} }},
                {{ ref: 201, role: "button", name: "Show 94", key: "id:go", state: {{ visible: true }} }},
            ];
            const now = [
                {{ ref: 729, role: "combobox", name: "Showing: 91", key: "id:hol", state: {{ visible: true }} }},
                {{ ref: 730, role: "combobox", name: "For:", key: "id:year", state: {{ visible: true }} }},
                {{ ref: 731, role: "button", name: "Show 91", key: "id:go", state: {{ visible: true }} }},
                {extra}
            ];
            const old = new Set([199, 200, 201]);
            const act = p => {{
                if (after && old.has(p.target.ref)) return {{ __error: "ref_stale" }};
                if (p.target.ref === 200) after = true;
                return {{ state: "s:2" }};
            }};
            return {{
                "tree.view": () => ({{ nodes: after ? now : before }}),
                "page.list": () => ({{ pages: [{{ page: "p1.1", url: after ? "{origin}/2027" : "https://cal.example/2026", title: "Cal" }}] }}),
                "act.select": act,
                "act.click": act,
            }};
        }})()"#
        )
    }

    #[test]
    fn a_list_renamed_by_the_page_loading_again_is_found_by_its_key() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             await p.select(200, '2027');\n\
             await p.select(199, 'All');",
            &calendar("", "https://cal.example"),
        );
        out.map_err(|e| format!("{e} {seen}")).unwrap();
        assert!(
            seen.contains(r#"["act.select",{"page":"p1.1","target":{"ref":729},"label":"All"}]"#)
                || seen.contains(r#""target":{"ref":729}"#),
            "{seen}"
        );
        assert!(
            seen.contains(r#"its name was \"Showing: 94\"; the same id hol"#),
            "the log says how it was found: {seen}"
        );
        // Every look for this was a peek with keys: the agent's own next view still shows it the change.
        assert!(seen.contains(r#""keys":true,"peek":true"#), "{seen}");
    }

    #[test]
    fn a_renamed_element_is_not_guessed_when_it_is_unsure_or_a_press() {
        // Two shown lists with that key now: nothing is guessed.
        let twin = r#"{ ref: 740, role: "combobox", name: "Showing: 91", key: "id:hol", state: { visible: true } },"#;
        let (out, _) = run(
            "const p = browser.page('p1.1');\nawait p.select(200, '2027');\nawait p.select(199, 'All');",
            &calendar(twin, "https://cal.example"),
        );
        assert!(out.unwrap_err().contains("ref_stale"));
        // The other one hidden: the shown one is the only one.
        let hidden = r#"{ ref: 740, role: "combobox", name: "Showing: 91", key: "id:hol", state: { visible: false } },"#;
        let (out, _) = run(
            "const p = browser.page('p1.1');\nawait p.select(200, '2027');\nawait p.select(199, 'All');",
            &calendar(hidden, "https://cal.example"),
        );
        out.unwrap();
        // A press acts only on what is surely the same: a renamed button isn't pressed by its key.
        let (out, _) = run(
            "const p = browser.page('p1.1');\nawait p.select(200, '2027');\nawait p.click(201);",
            &calendar("", "https://cal.example"),
        );
        assert!(out.unwrap_err().contains("ref_stale"));
        // Another site now: nothing there is the element the script saw.
        let (out, _) = run(
            "const p = browser.page('p1.1');\nawait p.select(200, '2027');\nawait p.select(199, 'All');",
            &calendar("", "https://elsewhere.example"),
        );
        assert!(out.unwrap_err().contains("ref_stale"));
    }

    #[test]
    fn a_key_is_pressed_where_the_keys_go_or_in_an_element() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             await p.press('Enter');\n\
             await p.press('7', { confirm: 'k1' });\n\
             await p.press(200, 'Enter');\n\
             const list = await p.find('combobox', 'For:');\n\
             await p.press(list, 'End', { confirm: 'k2' });\n\
             await list.press('Home');\n\
             await p.press('#q', 'Tab');",
            &calendar("", "https://cal.example").replace(
                r#""act.click": act,"#,
                r#""act.click": act, "act.press": () => ({ state: "s:2" }),"#,
            ),
        );
        out.map_err(|e| format!("{e} {seen}")).unwrap();
        for said in [
            r#"["act.press",{"page":"p1.1","key":"Enter"}]"#,
            r#"["act.press",{"confirm":"k1","page":"p1.1","key":"7"}]"#,
            r#"["act.press",{"page":"p1.1","key":"Enter","target":{"ref":200}}]"#,
            r#"["act.press",{"confirm":"k2","page":"p1.1","key":"End","target":{"ref":200}}]"#,
            r##"["act.press",{"page":"p1.1","key":"Tab","target":{"selector":"#q"}}]"##,
        ] {
            assert!(seen.contains(said), "{said} in {seen}");
        }
        assert!(
            seen.contains(r#""key":"Home","target":{"ref":200}"#),
            "{seen}"
        );
        let (out, _) = run("await browser.page('p1.1').press({ ref: 200 });", PAGE);
        assert!(out.unwrap_err().contains("an element and a key"));
    }

    #[test]
    fn a_timeout_waits_without_holding_the_script_and_can_be_cleared() {
        let (out, seen) = run(
            "const order = [];\n\
             setTimeout((what) => order.push(what), 50, 'later');\n\
             const gone = setTimeout(() => order.push('cleared'), 10);\n\
             clearTimeout(gone);\n\
             order.push('now');\n\
             await new Promise((r) => setTimeout(r, 2000));\n\
             result([order, typeof setInterval]);",
            PAGE,
        );
        assert_eq!(out.unwrap(), r#"[["now","later"],"undefined"]"#);
        assert!(seen.contains("[50,10,2000]"), "{seen}");
    }

    /// A page with a search box whose first typing finds it drawn anew. `enter` is what a press of Enter answers.
    fn search(enter: &str) -> String {
        format!(
            r#"(() => {{
            let typed = 0;
            return {{
                "tree.view": {{ state: "s:d1.0", nodes: [{{ ref: 9, role: "textbox", name: "Search", state: {{ visible: true }} }}] }},
                "page.list": {{ pages: [{{ page: "p1.1", url: "https://example.com/" }}] }},
                "act.type": () => (typed++ ? {{ state: "s:1" }} : {{ __error: "ref_stale" }}),
                "act.press": {enter},
            }};
        }})()"#
        )
    }

    #[test]
    fn submit_presses_enter_once_when_the_text_is_in() {
        let script = "const p = browser.page('p1.1');\n\
                      const box = await p.find('textbox', 'Search');\n\
                      result(await box.type('tea', { submit: true, clear: true }));";
        let (out, seen) = run(script, &search(r#"{ state: "s:2" }"#));
        assert_eq!(out.unwrap(), r#"{"state":"s:2"}"#);
        // The text was typed again into the box as it is now; Enter is one press, where the keyboard is.
        let typed = r#"["act.type",{"clear":true,"page":"p1.1","target":{"ref":9},"text":"tea"}]"#;
        let enter = r#"["act.press",{"page":"p1.1","key":"Enter"}]"#;
        assert_eq!(seen.matches(typed).count(), 2, "{seen}");
        assert_eq!(seen.matches(enter).count(), 1, "{seen}");
        assert!(seen.rfind(typed) < seen.find(enter), "{seen}");
        // One that is held says that the text needn't be typed again.
        let (out, seen) = run(script, &search(r#"{ __error: "needs_confirmation" }"#));
        let why = out.unwrap_err();
        assert!(why.contains("the text is typed already"), "{why}");
        assert_eq!(seen.matches("act.press").count(), 1, "{seen}");
        // Without it nothing is pressed.
        let (_, seen) = run(
            "await browser.page('p1.1').type('#q', 'tea', { submit: false });",
            &search("{}"),
        );
        assert!(!seen.contains("act.press"), "{seen}");
    }

    #[test]
    fn a_page_is_read_as_far_as_the_script_asked() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             result([await p.read({ max_bytes: 0 }), await p.read({ max_bytes: 3, now: true })]);\n\
             await p.read({ find: '', max_bytes: 0 });",
            r#"{ "tree.read": p => (p.max_bytes === undefined ? { state: "s:d1.0", text: "abcdef" }
                : { state: "s:d1.0", text: "abcdef".slice(0, p.max_bytes), blob: { bytes: 6 } }) }"#,
        );
        assert_eq!(out.unwrap(), r#"["abcdef","abc"]"#);
        let all = r#"["tree.read",{"page":"p1.1","format":"text"}]"#;
        assert_eq!(seen.matches(all).count(), 2, "{seen}");
        assert!(seen.contains(r#"{"now":true,"page":"p1.1","format":"text","max_bytes":3}"#));
        assert!(
            seen.contains("read gave the first 3 of 6 bytes (max_bytes)"),
            "{seen}"
        );
    }

    #[test]
    fn a_view_that_finds_nothing_says_so_once() {
        let (out, seen) = run(
            "const p = browser.page('p1.1');\n\
             for (const words of ['Next', 'Next', 'Last']) await p.view({ find: words });\n\
             await p.view('Send');\n\
             await p.view();\n\
             await p.findAll('text', 'Elsewhere');\n\
             await p.click(7, 5000);",
            r#"{ "tree.view": p => ({ state: "s:d1.0", nodes: p.find && p.find !== "Send" ? [] : [{ ref: 7, role: "button", name: "Send" }] }),
                 "page.list": { pages: [] }, "act.click": { state: "s:1" } }"#,
        );
        out.unwrap();
        for (said, times) in [
            (r#"no element with \"Next\""#, 1),
            (r#"no element with \"Last\""#, 1),
            (r#"no element with"#, 2),
            ("ignored: 5000 (options are an object", 1),
        ] {
            assert_eq!(seen.matches(said).count(), times, "{said}: {seen}");
        }
    }

    #[test]
    fn what_a_script_collected_goes_into_a_file() {
        let (out, seen) = run(
            "result(await browser.save('rows.csv', 'a,b\\n1,2'));\n\
             await browser.save('rows.json', [{ a: 1 }, null]);\n\
             await browser.save('half', 'x\\ud83d');",
            r#"{ "file.save": p => ({ path: "/f/" + p.name, bytes: p.text.length }) }"#,
        );
        assert_eq!(out.unwrap(), r#"{"path":"/f/rows.csv","bytes":7}"#);
        for said in [
            r#"["file.save",{"name":"rows.csv","text":"a,b\n1,2"}]"#,
            r#"["file.save",{"name":"rows.json","text":"[{\"a\":1},null]"}]"#,
            "[\"file.save\",{\"name\":\"half\",\"text\":\"x\u{fffd}\"}]",
        ] {
            assert!(seen.contains(said), "{said} in {seen}");
        }
        for wrong in ["browser.save('rows.csv')", "browser.save(['a'], 'b')"] {
            let (out, seen) = run(&format!("await {wrong};"), "{}");
            let why = out.unwrap_err();
            assert!(why.contains("a file's name and what goes into it"), "{why}");
            assert!(!seen.contains("file.save"), "{seen}");
        }
    }

    /// What the page's methods send are fields that their protocol methods have: one written wrong here would only be
    /// passed over.
    #[test]
    fn every_field_sent_is_one_its_method_has() {
        let (out, seen) = run(
            "const p = await browser.open('https://example.com/', { reuse: true });\n\
             const used = new Set();\n\
             const page = new Proxy(p, { get: (o, k) => {\n\
                 used.add(k);\n\
                 return typeof o[k] === 'function' ? o[k].bind(o) : o[k];\n\
             } });\n\
             for (const k of ['info', 'url', 'title', 'view', 'read', 'extract', 'back', 'forward', 'reload', 'scroll',\n\
                 'sleepAfter', 'awake', 'screenshot', 'close']) await page[k]();\n\
             await page.view({ find: 'Send' });\n\
             await page.read({ find: 'Send', max_bytes: 9 });\n\
             await page.extract('tables');\n\
             await page.find('button', 'Send');\n\
             await page.findAll('button');\n\
             await page.exists('button');\n\
             for (const k of ['click', 'dblclick', 'hover', 'focus', 'scroll']) await page[k](7);\n\
             await page.fill(7, 'a');\n\
             await page.type(7, 'a', { submit: true, clear: true });\n\
             await page.press(7, 'Enter', { confirm: 'k' });\n\
             await page.select(7, 'a');\n\
             await page.check(7);\n\
             await page.navigate('https://example.com/');\n\
             await page.waitFor('a', { timeout_ms: 5, gone: true });\n\
             await page.waitForSelector('a');\n\
             await page.screenshot({ full: true, name: 'a.png', format: 'png', max_width: 5 });\n\
             await browser.save('a.md', 'a');\n\
             result(Object.getOwnPropertyNames(Page.prototype).filter(k => k !== 'constructor' && !used.has(k)));",
            r#"new Proxy({
                "page.open": { page: "p1.1" },
                "page.list": { pages: [{ page: "p1.1", url: "https://example.com/", title: "Example" }] },
                "tree.view": { state: "s:d1.0", nodes: [{ ref: 7, role: "button", name: "Send" }] },
                "tree.read": { state: "s:d1.0", text: "Send" },
            }, { get: (o, m) => o[m] || { state: "s:1" } })"#,
        );
        assert_eq!(out.unwrap(), "[]", "methods that this test doesn't call");
        let seen: serde_json::Value = serde_json::from_str(&seen).unwrap();
        let fields = pw_protocol::schema::method_fields();
        let calls = seen[0].as_array().unwrap();
        assert!(calls.len() > 30, "{calls:?}");
        for call in calls {
            let method = call[0].as_str().unwrap();
            for field in call[1].as_object().unwrap().keys() {
                assert!(fields[method].contains(field), "{method} has no {field}");
            }
        }
    }
}

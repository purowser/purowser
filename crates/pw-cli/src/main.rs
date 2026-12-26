//! `pw`: drive Purowser from a terminal or a shell script. Talks to the user's browser (Purowser →
//! Allow Agent Control) or, with `--session`, to a headless session of `purowserd`.
//!
//! ```text
//! pw [--agent <name>] [--session <id>] [--json] [--pace instant|quick|person] <command> [args]
//!   pages                         list your pages
//!   open <url>                    open a page (prints its id)
//!   view <page> [--all] [--peek]  interactive elements with refs (--peek: for a program that shows the page; what
//!                                 the agent's own next look tells it stays the same)
//!   read <page> [--text]          main content as Markdown (or all visible text)
//!   click <page> <ref|css>        trusted click
//!                                 (a step that sends is shown first; it goes with --confirm <the key shown>: click,
//!                                 press, type --enter, net-replay)
//!   type <page> <ref|css> <text>  click into a field and type; --clear replaces its content, --enter submits
//!   fill-form <page> <ref|css> <text> … [--select <ref|css> <option>] [--check|--uncheck <ref|css>]
//!                                 several fields as one action, in the order given
//!   press <page> <key>            Enter, Tab, Escape, Shift+Tab, …
//!   wait <page> <text>            until the text is on the page
//!   shot <page> <file.png|jpg> [--full]   screenshot of the viewport, or of the whole page
//!   extract <page> [kind,…]       tables, lists, forms, jsonld, meta, images as JSON (default: all but images)
//!   images <page>                 the images shown: address, size, alt, ref
//!   save <page> <url> [name]      download with the page's session into your folder (prints the path)
//!   upload <page> <ref|css> <file…>   answer the file chooser the element opens
//!   copy-image <page> <ref|css|url>   copy an image to your own clipboard (not the user's)
//!   paste <page> [ref|css] [--native]   paste it into the element (default: the focused one); --native through
//!                                 the Mac clipboard, if the user allows agents to use it
//!   close <page>
//!   journal [--since N]           your history: events and actions
//!   events [--follow] [--kinds k,family.] [--page P]   buffered events, or every new one as it happens
//!   script <file.js|-> [--args JSON] [--timeout S]   run a script (sandboxed), print its result
//!   net [--page P] [--url S] [--since N]   requests your pages made
//!   net-get <id>                  one request in full (headers, bodies)
//!   net-replay <id>               send it again, print the response
//!   net-block <url-glob>          drop matching requests (rule)
//!   net-mock <url-glob> <body>    answer matching requests with <body> (rule)
//!   net-rules | net-unrule <id>   your rules
//!   net-decrypt on|off            see inside HTTPS (asks the user in their browser)
//!   sessions | session-new [name] | session-close <id> | session-delete <id>   (daemon)
//!   workflows [--url U]           your learned workflows (for a page: those that apply there)
//!   workflow-save <file.json|->   save a workflow (its JSON step list)
//!   workflow-show <name>          its steps, one per line
//!   workflow-run <name> [--params JSON] [--allow-side-effects]   run it; questions are asked here
//!   workflow-delete <name>
//! ```
//! With `--speculative-workflows` (`pw_protocol::features`; without it these commands don't exist):
//! ```text
//!   workflow-spawn <name|file.json|-> --items JSON [--done JSON] [--wait]
//!                                 hand items to a background run of a saved workflow or a draft: each item's
//!                                 parameters; --done: the items done by hand, with what they gave
//!   workflow-status <run> [--wait]   its state and results
//!   workflow-cancel <run> | workflow-resume <run>
//! ```

use std::process::ExitCode;

use pw_mcp::client::{Client, Endpoint, agent_token, default_daemon_socket, default_profile};
use serde_json::{Value, json};

const USAGE: &str = "usage: pw [--agent <name>] [--profile <dir> | --socket <path>] [--session <id>] [--json] [--pace instant|quick|person] [--speculative-workflows] <command> [args]";

struct Opts {
    agent: String,
    /// The browser profile to reach (default: the user's); `--socket` names a control socket directly, or with
    /// `--session` / daemon commands the daemon's socket.
    profile: Option<std::path::PathBuf>,
    socket: Option<std::path::PathBuf>,
    session: Option<String>,
    json: bool,
    /// Speculative workflows on for this call (`pw_protocol::features`): the browser is asked for the feature, and
    /// the `workflow-spawn` family of commands exists.
    speculative: bool,
    /// The pace of this agent's input (`hello`'s `pace`): `instant`, `quick` or `person`.
    pace: Option<String>,
    rest: Vec<String>,
}

fn parse() -> Result<Opts, String> {
    let mut o = Opts {
        agent: CLI_AGENT.into(),
        profile: None,
        socket: None,
        session: None,
        json: false,
        speculative: false,
        pace: None,
        rest: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--agent" => o.agent = it.next().ok_or("--agent needs a name")?,
            "--session" => o.session = Some(it.next().ok_or("--session needs an id")?),
            "--json" => o.json = true,
            "--pace" => o.pace = Some(it.next().ok_or("--pace needs instant, quick or person")?),
            f if f == pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG => o.speculative = true,
            "--profile" => o.profile = Some(it.next().ok_or("--profile needs a directory")?.into()),
            "--socket" => o.socket = Some(it.next().ok_or("--socket needs a path")?.into()),
            _ => o.rest.push(a),
        }
    }
    Ok(o)
}

fn target(s: &str) -> Value {
    match s
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<u32>()
    {
        Ok(r) => json!({ "ref": r }),
        Err(_) => json!({ "selector": s }),
    }
}

/// `fill-form`'s fields, in the order given: `<ref|css> <text>` pairs, `--select <ref|css> <option>`,
/// `--check <ref|css>` and `--uncheck <ref|css>`.
fn form_fields(args: &[String]) -> Result<Vec<Value>, String> {
    fn next<'a>(it: &mut std::slice::Iter<'a, String>, what: &str) -> Result<&'a str, String> {
        it.next()
            .map(String::as_str)
            .ok_or_else(|| format!("fill-form: {what} missing"))
    }
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        out.push(match a.as_str() {
            "--select" => {
                let t = target(next(&mut it, "the field after --select")?);
                json!({ "target": t, "label": next(&mut it, "the option after --select")? })
            }
            "--check" => json!({ "target": target(next(&mut it, "the field after --check")?), "checked": true }),
            "--uncheck" => {
                json!({ "target": target(next(&mut it, "the field after --uncheck")?), "checked": false })
            }
            field => json!({ "target": target(field), "text": next(&mut it, &format!("the text for {field}"))? }),
        });
    }
    if out.is_empty() {
        return Err("fill-form: no fields".into());
    }
    Ok(out)
}

fn arg<'a>(rest: &'a [String], i: usize, what: &str) -> Result<&'a str, String> {
    rest.get(i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing {what}"))
}

fn rpc_text(e: pw_protocol::RpcError) -> String {
    let kind = serde_json::to_value(e.kind())
        .ok()
        .and_then(|k| k.as_str().map(str::to_owned))
        .unwrap_or_default();
    format!("{kind}: {}", e.message)
}

/// `workflow-run <name> [--params JSON] [--allow-side-effects]`: runs it; a question (`needs_input`) is asked on
/// the terminal and the run goes on with the answer. Prints the result, or where and why it diverged.
fn workflow_run(c: &mut Client, r: &[String]) -> Result<Value, String> {
    let name = arg(r, 1, "name")?;
    let mut p = json!({ "name": name });
    if let Some(v) = r
        .iter()
        .position(|a| a == "--params")
        .and_then(|i| r.get(i + 1))
    {
        p["params"] = serde_json::from_str(v).map_err(|e| format!("--params: {e}"))?;
    }
    p["allow_side_effects"] = json!(r.iter().any(|a| a == "--allow-side-effects"));
    loop {
        let out = c.call_raw("workflow.run", p.clone()).map_err(rpc_text)?;
        match out["status"].as_str() {
            Some("needs_input") => {
                eprintln!("{}", out["question"].as_str().unwrap_or("?"));
                for (i, choice) in out["choices"].as_array().into_iter().flatten().enumerate() {
                    eprintln!(
                        "  {i}: {}",
                        choice
                            .as_str()
                            .map_or_else(|| choice.to_string(), str::to_owned)
                    );
                }
                let mut line = String::new();
                if std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| e.to_string())?
                    == 0
                {
                    return Err("no answer (end of input)".into());
                }
                let line = line.trim();
                let answer = match (out["choices"].is_array(), line.parse::<u64>()) {
                    (true, Ok(i)) => json!(i),
                    _ => json!(line),
                };
                p = json!({
                    "name": name,
                    "resume": out["state"],
                    "answer": answer,
                    "allow_side_effects": p["allow_side_effects"],
                });
            }
            _ => return Ok(out),
        }
    }
}

/// `events [--follow] [--kinds a,b.] [--page P]`: what is buffered, or (`--follow`) every event as it happens.
fn events(c: &mut Client, r: &[String], json_out: bool) -> Result<Value, String> {
    let opt = |name: &str| r.iter().position(|a| a == name).and_then(|i| r.get(i + 1));
    let page = opt("--page").cloned();
    let kinds: Option<Vec<String>> =
        opt("--kinds").map(|k| k.split(',').map(str::to_string).collect());
    let print = |e: &Value| {
        if json_out {
            println!("{e}");
        } else {
            let data = e
                .get("data")
                .filter(|d| !d.is_null())
                .map(|d| format!("  {d}"))
                .unwrap_or_default();
            println!(
                "{:>6}  {:<22} {}{data}",
                e["seq"],
                e["kind"].as_str().unwrap_or(""),
                e["page"].as_str().unwrap_or("-")
            );
        }
    };
    if !r.iter().any(|a| a == "--follow") {
        let mut p = json!({ "max": 4096 });
        if let Some(page) = &page {
            p["page"] = json!(page);
        }
        let got = c.call_raw("events.poll", p).map_err(rpc_text)?;
        for e in got["events"].as_array().into_iter().flatten() {
            print(e);
        }
        return Ok(Value::Null);
    }
    let mut p = json!({});
    if let Some(page) = &page {
        p["page"] = json!(page);
    }
    if let Some(k) = &kinds {
        p["kinds"] = json!(k);
    }
    c.call_raw("events.subscribe", p).map_err(rpc_text)?;
    loop {
        match c.next_push(std::time::Duration::from_secs(3600)) {
            Some(n) => match n.push {
                pw_protocol::envelope::Push::Event(e) => {
                    print(&serde_json::to_value(&e.event).unwrap_or_default())
                }
                pw_protocol::envelope::Push::Lagged(l) => eprintln!(
                    "pw: events were dropped while you fell behind; `pw journal` has them (since {} ms)",
                    l.since_ts
                ),
            },
            // Timed out with nothing, or the connection ended: check it is still there.
            None => {
                c.call_raw("page.list", json!({})).map_err(rpc_text)?;
            }
        }
    }
}

fn id_arg(rest: &[String]) -> Result<u64, String> {
    arg(rest, 1, "id")?
        .trim_start_matches('#')
        .parse()
        .map_err(|_| "id: a number (from `pw net`)".to_string())
}

fn run(o: &Opts) -> Result<Value, String> {
    let cmd = o.rest.first().map(String::as_str).unwrap_or("help");
    let daemon_cmd = matches!(
        cmd,
        "sessions" | "session-new" | "session-close" | "session-delete"
    );
    let daemon = || o.socket.clone().unwrap_or_else(default_daemon_socket);
    let endpoint = match (&o.session, daemon_cmd) {
        (_, true) => Endpoint::Daemon(daemon()),
        (Some(s), false) => Endpoint::Session {
            daemon: daemon(),
            session: s.clone(),
        },
        (None, false) => match (&o.socket, &o.profile) {
            (Some(s), _) => Endpoint::Socket(s.clone()),
            (None, Some(p)) => Endpoint::Profile(p.clone()),
            (None, None) => Endpoint::Profile(default_profile().ok_or("HOME is not set")?),
        },
    };
    let token = if daemon_cmd {
        "pw".to_string()
    } else {
        agent_token(&o.agent).unwrap_or_else(|_| o.agent.clone())
    };
    // The user's leave for an agent to sign in to a site: written straight into the profile, never through the
    // agents' protocol (D-41).
    // The user's answers to what agents ask (D-42): read and written straight in the profile, never through the
    // agents' protocol.
    if cmd == "approvals" || cmd == "approval" {
        let profile = match &o.profile {
            Some(p) => p.clone(),
            None => default_profile().ok_or("HOME is not set")?,
        };
        return if cmd == "approvals" {
            Ok(approvals(&profile))
        } else {
            set_approval(
                &profile,
                arg(&o.rest, 1, "name")?,
                arg(&o.rest, 2, "answer")?,
            )
        };
    }
    // What agents may do on each site (D-49): read and written straight in the profile, never through the agents'
    // protocol.
    if cmd == "site-policies" || cmd == "site-policy" {
        let profile = match &o.profile {
            Some(p) => p.clone(),
            None => default_profile().ok_or("HOME is not set")?,
        };
        return if cmd == "site-policies" {
            Ok(site_policies(&profile))
        } else {
            set_site_policy(
                &profile,
                arg(&o.rest, 1, "site")?,
                arg(&o.rest, 2, "policy")?,
            )
        };
    }
    if cmd == "credential-grant" {
        let profile = match &o.profile {
            Some(p) => p.clone(),
            None => default_profile().ok_or("HOME is not set")?,
        };
        let (agent, site) = (arg(&o.rest, 1, "agent")?, site(arg(&o.rest, 2, "site")?));
        return grant(&profile, agent, &site);
    }
    let mut c = Client::new(endpoint, token);
    if o.speculative {
        c = c.with_feature(pw_protocol::features::SPECULATIVE_WORKFLOWS);
    }
    if let Some(pace) = &o.pace {
        c = c.with_pace(pace);
    }
    let r = &o.rest;
    if cmd == "events" {
        return events(&mut c, r, o.json);
    }
    if cmd == "workflow-run" {
        return workflow_run(&mut c, r);
    }
    // A step that sends is shown first: the key it is shown with goes back as `--confirm <key>`.
    let confirm = r
        .iter()
        .position(|a| a == "--confirm")
        .and_then(|i| r.get(i + 1))
        .cloned();
    let confirmed = |mut params: Value| {
        if let Some(key) = &confirm {
            params["confirm"] = json!(key);
        }
        params
    };
    let mut call = |method: &str, params: Value| {
        c.call_raw(method, params).map_err(|e| {
            let kind = serde_json::to_value(e.kind())
                .ok()
                .and_then(|k| k.as_str().map(str::to_owned))
                .unwrap_or_default();
            let held = |key: &str| e.data.detail.get(key).and_then(Value::as_str);
            match (kind.as_str(), held("preview"), held("confirm")) {
                ("needs_confirmation", Some(preview), Some(key)) => format!(
                    "{kind}: {}\n{preview}\nIf that is what you mean, run it again with --confirm {key} (after `type … --enter` \
                     the text is typed already: `pw press <page> Enter --confirm {key}`)",
                    e.message
                ),
                _ => format!("{kind}: {}", e.message),
            }
        })
    };
    // The CLI's own agent saves into the agents' shared vault; with `--agent <name>`, into that agent's own.
    let shared = shared_vault(&o.agent);
    match cmd {
        "pages" => call("page.list", json!({})),
        "credential-add" => {
            let (site, username) = (arg(r, 1, "site")?, arg(r, 2, "username")?);
            let password = read_password(&format!("password for {username} on {site}: "))?;
            call(
                "credential.add",
                json!({ "site": site, "username": username, "password": password, "shared": shared }),
            )
        }
        "credential-remove" => call(
            "credential.remove",
            json!({ "site": arg(r, 1, "site")?, "username": arg(r, 2, "username")?, "shared": shared }),
        ),
        "credentials" => call("credential.list", json!({})),
        "open" => call("page.open", json!({ "url": arg(r, 1, "url")? })),
        "view" => {
            let budget = if r.iter().any(|a| a == "--all") {
                json!(0)
            } else {
                Value::Null
            };
            call(
                "tree.view",
                json!({ "page": arg(r, 1, "page")?, "budget_bytes": budget, "peek": r.iter().any(|a| a == "--peek") }),
            )
        }
        "read" => {
            let format = if r.iter().any(|a| a == "--text") {
                "text"
            } else {
                "markdown"
            };
            call(
                "tree.read",
                json!({ "page": arg(r, 1, "page")?, "format": format }),
            )
        }
        "click" => call(
            "act.click",
            confirmed(
                json!({ "page": arg(r, 1, "page")?, "target": target(arg(r, 2, "ref or selector")?) }),
            ),
        ),
        "type" => {
            let page = arg(r, 1, "page")?;
            let res = call(
                "act.type",
                json!({ "page": page, "target": target(arg(r, 2, "ref or selector")?), "text": arg(r, 3, "text")?, "clear": r.iter().any(|a| a == "--clear") }),
            )?;
            if r.iter().any(|a| a == "--enter") {
                call(
                    "act.press",
                    confirmed(json!({ "page": page, "key": "Enter" })),
                )
            } else {
                Ok(res)
            }
        }
        "fill-form" => call(
            "act.fill_form",
            json!({ "page": arg(r, 1, "page")?, "fields": form_fields(r.get(2..).unwrap_or_default())? }),
        ),
        "press" => call(
            "act.press",
            confirmed(json!({ "page": arg(r, 1, "page")?, "key": arg(r, 2, "key")? })),
        ),
        "wait" => call(
            "wait.text",
            json!({ "page": arg(r, 1, "page")?, "text": arg(r, 2, "text")?, "timeout_ms": 30_000 }),
        ),
        "shot" => {
            let file = arg(r, 2, "file")?;
            let png = file.ends_with(".png");
            let shot = call(
                "page.screenshot",
                json!({ "page": arg(r, 1, "page")?, "format": if png { "png" } else { "jpeg" }, "full": r.iter().any(|a| a == "--full") }),
            )?;
            let bytes = base64_decode(shot["data"].as_str().unwrap_or_default())?;
            std::fs::write(file, &bytes).map_err(|e| format!("{file}: {e}"))?;
            Ok(
                json!({ "file": file, "bytes": bytes.len(), "width": shot["width"], "height": shot["height"], "state": shot["state"], "viewport": shot["viewport"], "cut": shot["cut"] }),
            )
        }
        "extract" => {
            let kinds: Vec<&str> = r.get(2).map(|k| k.split(',').collect()).unwrap_or_default();
            call(
                "tree.extract",
                json!({ "page": arg(r, 1, "page")?, "kinds": kinds }),
            )
        }
        "images" => call(
            "tree.extract",
            json!({ "page": arg(r, 1, "page")?, "kinds": ["images"] }),
        ),
        "save" => call(
            "net.save",
            json!({ "page": arg(r, 1, "page")?, "url": arg(r, 2, "url")?, "name": r.get(3) }),
        ),
        "copy-image" => {
            let what = arg(r, 2, "ref, selector or url")?;
            let mut params = json!({ "page": arg(r, 1, "page")? });
            if what.starts_with("http://")
                || what.starts_with("https://")
                || what.starts_with("data:")
            {
                params["url"] = json!(what);
            } else {
                params["target"] = target(what);
            }
            call("act.copy_image", params)
        }
        "paste" => {
            let mut params = json!({ "page": arg(r, 1, "page")? });
            if let Some(t) = r.get(2).filter(|t| !t.starts_with("--")) {
                params["target"] = target(t);
            }
            if r.iter().any(|a| a == "--native") {
                params["clipboard"] = json!("system");
            }
            call("act.paste", params)
        }
        "upload" => {
            let files: Vec<String> = r
                .iter()
                .skip(3)
                .map(|f| {
                    std::path::absolute(f)
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| f.clone())
                })
                .collect();
            if files.is_empty() {
                return Err("upload needs a file".into());
            }
            call(
                "act.upload",
                json!({ "page": arg(r, 1, "page")?, "target": target(arg(r, 2, "ref or selector")?), "files": files }),
            )
        }
        "close" => call("page.close", json!({ "page": arg(r, 1, "page")? })),
        "journal" => {
            let since = r
                .iter()
                .position(|a| a == "--since")
                .and_then(|i| r.get(i + 1))
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            call("journal.query", json!({ "since": since, "limit": 200 }))
        }
        "script" => {
            let opt = |name: &str| r.iter().position(|a| a == name).and_then(|i| r.get(i + 1));
            let file = arg(r, 1, "file.js (or - for stdin)")?;
            let source = if file == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
                    .map_err(|e| e.to_string())?;
                s
            } else {
                std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?
            };
            let mut p = json!({ "source": source });
            if let Some(a) = opt("--args") {
                p["args"] = serde_json::from_str(a).map_err(|e| format!("--args: {e}"))?;
            }
            if let Some(t) = opt("--timeout").and_then(|t| t.parse::<f64>().ok()) {
                p["timeout_ms"] = json!((t * 1000.0) as u64);
            }
            call("script.run", p)
        }
        "net" => {
            let opt = |name: &str| r.iter().position(|a| a == name).and_then(|i| r.get(i + 1));
            let mut p = json!({ "limit": 1000 });
            if let Some(v) = opt("--page") {
                p["page"] = json!(v);
            }
            if let Some(v) = opt("--url") {
                p["url"] = json!(v);
            }
            if let Some(v) = opt("--since").and_then(|v| v.parse::<u64>().ok()) {
                p["since"] = json!(v);
            }
            call("net.list", p)
        }
        "net-get" => call("net.get", json!({ "id": id_arg(r)? })),
        "net-replay" => call("net.replay", confirmed(json!({ "id": id_arg(r)? }))),
        "net-block" => call(
            "net.intercept",
            json!({ "url": arg(r, 1, "url glob")?, "action": {"type": "drop"} }),
        ),
        "net-mock" => call(
            "net.intercept",
            json!({ "url": arg(r, 1, "url glob")?, "action": {"type": "fulfill", "body": arg(r, 2, "body")?} }),
        ),
        "net-rules" => call("net.rules", json!({})),
        "net-unrule" => call("net.unintercept", json!({ "id": id_arg(r)? })),
        "net-decrypt" => {
            let on = match arg(r, 1, "on|off")? {
                "on" => true,
                "off" => false,
                other => return Err(format!("net-decrypt: on or off, not {other}")),
            };
            call("net.config", json!({ "decrypt": on }))
        }
        "workflows" => {
            let url = r
                .iter()
                .position(|a| a == "--url")
                .and_then(|i| r.get(i + 1));
            call("workflow.list", json!({ "url": url }))
        }
        "workflow-show" => call("workflow.get", json!({ "name": arg(r, 1, "name")? })),
        "workflow-save" => {
            let file = arg(r, 1, "file.json (or - for stdin)")?;
            let text = if file == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
                    .map_err(|e| e.to_string())?;
                s
            } else {
                std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?
            };
            let spec: Value = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
            call("workflow.save", spec)
        }
        "workflow-delete" => call("workflow.delete", json!({ "name": arg(r, 1, "name")? })),
        // Speculative workflows: there only with the flag.
        "workflow-spawn" if o.speculative => {
            let what = arg(
                r,
                1,
                "a saved workflow's name, or a draft's file.json (or - for stdin)",
            )?;
            let flag = |name: &str| -> Result<Option<Value>, String> {
                match r.iter().position(|a| a == name).and_then(|i| r.get(i + 1)) {
                    Some(v) => serde_json::from_str(v)
                        .map(Some)
                        .map_err(|e| format!("{name}: {e}")),
                    None => Ok(None),
                }
            };
            let mut p = json!({ "items": flag("--items")?.ok_or("--items needs the items' parameters as JSON")? });
            if what == "-" || what.ends_with(".json") {
                let text = if what == "-" {
                    let mut s = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)
                        .map_err(|e| e.to_string())?;
                    s
                } else {
                    std::fs::read_to_string(what).map_err(|e| format!("{what}: {e}"))?
                };
                p["spec"] = serde_json::from_str(&text).map_err(|e| format!("{what}: {e}"))?;
            } else {
                p["name"] = json!(what);
            }
            if let Some(done) = flag("--done")? {
                p["done"] = done;
            }
            let spawned = call("workflow.spawn", p)?;
            if r.iter().any(|a| a == "--wait") {
                wait_for_run(&mut call, spawned["run"].as_str().unwrap_or_default())
            } else {
                Ok(spawned)
            }
        }
        "workflow-status" if o.speculative => {
            let run = arg(r, 1, "run")?;
            if r.iter().any(|a| a == "--wait") {
                wait_for_run(&mut call, run)
            } else {
                call("workflow.status", json!({ "run": run }))
            }
        }
        "workflow-cancel" if o.speculative => {
            call("workflow.cancel", json!({ "run": arg(r, 1, "run")? }))
        }
        "workflow-resume" if o.speculative => {
            call("workflow.resume", json!({ "run": arg(r, 1, "run")? }))
        }
        "sessions" => call("session.list", json!({})),
        "session-new" => call("session.create", json!({ "name": r.get(1) })),
        "session-close" => call("session.close", json!({ "session": arg(r, 1, "session")? })),
        "session-delete" => call(
            "session.delete",
            json!({ "session": arg(r, 1, "session")? }),
        ),
        _ => Err(format!("{USAGE}\n{}", HELP)),
    }
}

/// A background run's status once it stopped running (asked again while it goes: a status call waits a minute at most).
fn wait_for_run(
    call: &mut impl FnMut(&str, Value) -> Result<Value, String>,
    run: &str,
) -> Result<Value, String> {
    loop {
        let s = call("workflow.status", json!({ "run": run, "wait_ms": 60_000 }))?;
        if !matches!(s["state"].as_str(), Some("running" | "queued")) {
            return Ok(s);
        }
    }
}

const HELP: &str = "commands: pages | open <url> | view <page> [--all] [--peek] | read <page> [--text] | click <page> <ref|css>
  (a step that sends is shown first; it then goes with --confirm <the key shown>: click, press, type --enter, net-replay)
  | type <page> <ref|css> <text> [--clear] [--enter]
  | fill-form <page> <ref|css> <text> … [--select <ref|css> <option>] [--check|--uncheck <ref|css>]
  | press <page> <key> | wait <page> <text> | shot <page> <file>
  | close <page> | journal [--since N] | script <file.js|-> [--args JSON] [--timeout S] | events [--follow] [--kinds a,b.] [--page P] | net [--page P] [--url S] [--since N] | net-get <id> | net-replay <id>
  | net-block <glob> | net-mock <glob> <body> | net-rules | net-unrule <id> | net-decrypt on|off
  | sessions | session-new [name] | session-close <id> | session-delete <id>
  | credentials | credential-add <site> <username> (password asked) | credential-remove <site> <username>
    (the agents' shared vault; with --agent <name>, that agent's own)
  | credential-grant <agent> <site>
  | approvals | approval <name> <ask|allow|refuse|default>   (what Purowser does when an agent asks; yours only)
  | site-policies | site-policy <site> <allow|ask|read-only|block|default|sends-go|sends-ask>   (what agents may do on a site; yours only)
  | workflows [--url U] | workflow-save <file.json|-> | workflow-show <name> | workflow-run <name> [--params JSON] [--allow-side-effects]
  | workflow-delete <name>";

/// Human-readable output for the common results; `--json` prints the raw result.
fn show(cmd: &str, v: &Value) {
    match cmd {
        "events" => {}
        "view" => match serde_json::from_value::<pw_protocol::methods::TreeViewResult>(v.clone()) {
            Ok(t) => println!("{}", pw_mcp::server::render_tree(&t)),
            Err(_) => println!("{v}"),
        },
        "read" => println!("{}", v["text"].as_str().unwrap_or_default()),
        "images" => {
            for i in v["images"].as_array().into_iter().flatten() {
                println!(
                    "[{}] {}x{}  {}  {}",
                    i["ref"],
                    i["width"],
                    i["height"],
                    i["src"].as_str().unwrap_or(""),
                    i["alt"].as_str().unwrap_or("")
                );
            }
        }
        "save" | "copy-image" => println!("{}", v["path"].as_str().unwrap_or("")),
        "open" => println!(
            "{}  {}  {}",
            v["page"].as_str().unwrap_or(""),
            v["title"].as_str().unwrap_or(""),
            v["url"].as_str().unwrap_or("")
        ),
        "pages" => {
            for p in v["pages"].as_array().into_iter().flatten() {
                println!(
                    "{}  {}  {}",
                    p["page"].as_str().unwrap_or(""),
                    p["title"].as_str().unwrap_or(""),
                    p["url"].as_str().unwrap_or("")
                );
            }
        }
        "sessions" => {
            for s in v["sessions"].as_array().into_iter().flatten() {
                let state = if s["running"] == true {
                    "running"
                } else {
                    "stopped"
                };
                println!(
                    "{}  {}  {state}",
                    s["session"].as_str().unwrap_or(""),
                    s["name"].as_str().unwrap_or("")
                );
            }
        }
        "session-new" => println!("{}", v["session"].as_str().unwrap_or("")),
        "script" => {
            for l in v["logs"].as_array().into_iter().flatten() {
                eprintln!("{}", l.as_str().unwrap_or_default());
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&v["result"]).unwrap_or_default()
            );
        }
        "workflows" => {
            for w in v["workflows"].as_array().into_iter().flatten() {
                println!(
                    "{}  v{}  {} runs, {} diverged{}",
                    w["name"].as_str().unwrap_or(""),
                    w["version"],
                    w["runs"],
                    w["divergences"],
                    if w["side_effects"] == true {
                        "  (changes things)"
                    } else {
                        ""
                    }
                );
            }
        }
        "workflow-show" => {
            match serde_json::from_value::<pw_protocol::workflow::Workflow>(v.clone()) {
                Ok(w) => {
                    for line in pw_protocol::workflow::describe(&w.spec) {
                        println!("{line}");
                    }
                }
                Err(_) => println!("{v}"),
            }
        }
        "workflow-spawn" | "workflow-status" | "workflow-cancel" | "workflow-resume" => {
            // A spawn that didn't wait answers only the run's id.
            if v.get("state").is_none() {
                println!(
                    "run {} ({} items)",
                    v["run"].as_str().unwrap_or(""),
                    v["items"]
                );
                return;
            }
            println!(
                "run {}: {} ({}/{} done)",
                v["run"].as_str().unwrap_or(""),
                v["state"].as_str().unwrap_or(""),
                v["done"],
                v["total"]
            );
            for item in v["items"].as_array().into_iter().flatten() {
                let state = item["state"].as_str().unwrap_or("");
                let what = match (&item["result"], item["reason"].as_str()) {
                    (_, Some(reason)) if state != "done" => reason.to_string(),
                    (Value::Null, _) => String::new(),
                    (Value::String(s), _) => s.clone(),
                    (other, _) => other.to_string(),
                };
                println!("  {} {state} {what}", item["index"]);
            }
        }
        "workflow-run" => match v["status"].as_str() {
            Some("done") => println!(
                "{}",
                serde_json::to_string_pretty(&v["result"]).unwrap_or_default()
            ),
            Some("diverged") => println!(
                "diverged at step {}: {}",
                v["step"].as_u64().map_or(0, |s| s + 1),
                v["reason"].as_str().unwrap_or("")
            ),
            Some("unknown_outcome") => println!(
                "unknown outcome at {}: {}",
                v["what"].as_str().unwrap_or(""),
                v["how_to_check"].as_str().unwrap_or("")
            ),
            _ => println!("{v}"),
        },
        "net" => match serde_json::from_value::<pw_protocol::methods::NetListResult>(v.clone()) {
            Ok(l) => {
                for e in &l.exchanges {
                    println!("{}", pw_mcp::server::exchange_line(e));
                }
            }
            Err(_) => println!("{v}"),
        },
        "net-get" | "net-replay" => {
            match serde_json::from_value::<pw_protocol::net::Exchange>(v.clone()) {
                Ok(e) => println!("{}", pw_mcp::server::exchange_text(&e)),
                Err(_) => println!("{v}"),
            }
        }
        "net-block" | "net-mock" => println!("rule {}", v["id"]),
        "net-decrypt" => println!("decrypt: {}", v["decrypt"]),
        _ => println!("{}", serde_json::to_string_pretty(v).unwrap_or_default()),
    }
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let val = |c: u8| -> Result<u32, String> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("bad base64".into()),
        } as u32)
    };
    let bytes: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, b) in chunk.iter().enumerate() {
            n |= val(*b)? << (18 - 6 * i);
        }
        let take = chunk.len().saturating_sub(1);
        for i in 0..take {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    let o = match parse() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("pw: {e}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let cmd = o.rest.first().cloned().unwrap_or_default();
    match run(&o) {
        Ok(v) if o.json => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Ok(v) => {
            show(&cmd, &v);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("pw: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A password from the terminal without echo, or the first line of stdin when it isn't a terminal.
fn read_password(prompt: &str) -> Result<String, String> {
    use std::io::{BufRead, IsTerminal, Write};
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
    if tty {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
        let _ = std::process::Command::new("stty")
            .arg("-echo")
            .stdin(std::fs::File::open("/dev/tty").map_err(|e| e.to_string())?)
            .status();
    }
    let mut line = String::new();
    let got = stdin.lock().read_line(&mut line);
    if tty {
        let _ = std::process::Command::new("stty")
            .arg("echo")
            .stdin(std::fs::File::open("/dev/tty").map_err(|e| e.to_string())?)
            .status();
        eprintln!();
    }
    got.map_err(|e| e.to_string())?;
    let password = line.trim_end_matches(['\n', '\r']).to_string();
    if password.is_empty() {
        return Err("no password given".into());
    }
    Ok(password)
}

/// The agent the CLI is when no `--agent` names another.
const CLI_AGENT: &str = "pw";

/// Whether the CLI's sign-ins go to the agents' shared vault: as its own agent, yes; as a named agent, to its own.
fn shared_vault(agent: &str) -> bool {
    agent == CLI_AGENT
}

/// `github.com` from `https://www.GitHub.com/login`.
fn site(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    let host = s.split_once("://").map_or(s.as_str(), |(_, r)| r);
    let host = host.split(['/', '?', '#', ':']).next().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// Every approval with its answer, and whether the user set it (else it is the default).
fn approvals(profile: &std::path::Path) -> Value {
    use pw_core::approvals::{Approval, Approvals, FILE};
    let all = std::fs::read(profile.join(FILE))
        .map(|b| Approvals::from_json(&b))
        .unwrap_or_default();
    let mut out = serde_json::Map::new();
    for a in Approval::ALL {
        out.insert(
            a.name().into(),
            json!({ "answer": all.get(a).name(), "set": all.set_answer(a).is_some() }),
        );
    }
    Value::Object(out)
}

/// `pw approval <name> <ask|allow|refuse|default>`.
fn set_approval(profile: &std::path::Path, name: &str, answer: &str) -> Result<Value, String> {
    use pw_core::approvals::{Answer, Approval, Approvals, FILE};
    let a = Approval::from_name(name).ok_or_else(|| {
        format!(
            "no approval {name:?}; there are: {}",
            Approval::ALL.map(Approval::name).join(", ")
        )
    })?;
    let answer =
        match answer {
            "default" => None,
            other => Some(Answer::from_name(other).ok_or_else(|| {
                format!("{name} takes ask, allow, refuse or default, not {other:?}")
            })?),
        };
    pw_core::sealed::rewrite(&profile.join(FILE), |now| {
        let mut all = match now {
            Some(bytes) => Approvals::parse(bytes)?,
            None => Approvals::default(),
        };
        all.set(a, answer);
        Ok(Some(all.to_json()))
    })?;
    Ok(approvals(profile)[name].clone())
}

/// Every site with a policy: `{"bank.example": {"policy": "block"}, …}` (a site not listed is `allow`).
fn site_policies(profile: &std::path::Path) -> Value {
    use pw_core::site_policies::{FILE, SitePolicies};
    let all = std::fs::read(profile.join(FILE))
        .map(|b| SitePolicies::from_json(&b))
        .unwrap_or_default();
    serde_json::to_value(&all.sites).unwrap_or_default()
}

/// `pw site-policy <site> <allow|ask|read-only|block|default|sends-go|sends-ask>`: `sends-go` is the bar's "Always
/// for this site" for agents' sends (D-50), `sends-ask` takes it back.
fn set_site_policy(profile: &std::path::Path, site: &str, policy: &str) -> Result<Value, String> {
    use pw_core::site_policies::{FILE, Policy, SitePolicies, site_key};
    let key = site_key(site)?;
    let sends = match policy {
        "sends-go" => Some(true),
        "sends-ask" => Some(false),
        _ => None,
    };
    let policy = match policy {
        "default" | "sends-go" | "sends-ask" => None,
        other => Some(Policy::from_name(other).ok_or_else(|| {
            format!(
                "{key} takes allow, ask, read-only, block, default, sends-go or sends-ask, not {other:?}"
            )
        })?),
    };
    pw_core::sealed::rewrite(&profile.join(FILE), |now| {
        let mut all = now.map(SitePolicies::from_json).unwrap_or_default();
        match sends {
            Some(go) => all.set_sends(&key, go)?,
            None => all.set(&key, policy)?,
        }
        Ok(Some(all.to_json()))
    })?;
    Ok(
        json!({ key.clone(): site_policies(profile).get(&key).cloned().unwrap_or(json!({ "policy": "allow" })) }),
    )
}

fn grant(profile: &std::path::Path, agent: &str, site: &str) -> Result<Value, String> {
    let path = profile.join("credential-grants.json");
    let mut v: Value = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({ "grants": [] }));
    let grants = v["grants"].as_array_mut().ok_or("damaged grants file")?;
    let pair = json!([agent, site]);
    if !grants.contains(&pair) {
        grants.push(pair);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&v).unwrap_or_default())
        .map_err(|e| e.to_string())?;
    std::fs::rename(tmp, &path).map_err(|e| e.to_string())?;
    Ok(json!({ "granted": [agent, site] }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cli_saves_into_the_shared_vault_unless_it_is_an_agent() {
        assert!(super::shared_vault("pw"));
        assert!(!super::shared_vault("claude"));
    }

    #[test]
    fn sites_are_named_like_the_vault_names_them() {
        assert_eq!(super::site("https://www.GitHub.com/login"), "github.com");
        assert_eq!(super::site("gist.github.com"), "gist.github.com");
        assert_eq!(super::site("127.0.0.1:8080"), "127.0.0.1");
    }

    use super::*;

    #[test]
    fn base64_round_trips_known_values() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
        assert_eq!(base64_decode("YWJj").unwrap(), b"abc");
        assert!(base64_decode("@@@@").is_err());
    }

    #[test]
    fn targets() {
        assert_eq!(target("12"), json!({"ref": 12}));
        assert_eq!(target("[7]"), json!({"ref": 7}));
        assert_eq!(target("#go"), json!({"selector": "#go"}));
    }
}

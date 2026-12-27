//! MCP server (stdio, newline-delimited JSON-RPC): exposes the browser to MCP clients as a small set of tools.
//! Every tool maps to one `pw-protocol` call on the agent's own tabs.

use std::io::{BufRead, Write};
use std::sync::Mutex;

use pw_protocol::RpcError;
use pw_protocol::methods as m;
use pw_protocol::types::{CallMeta, NodeRef, PageId, Target};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::client::Client;

/// MCP revisions this server speaks, newest first.
const MCP_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Tool calls answered at once at most; each has its own connection to the browser (the same agent).
const PARALLEL: usize = 8;

/// The browser connections tool calls use, opened as needed up to `PARALLEL`.
struct Pool {
    idle: Mutex<(Vec<Client>, usize)>,
    freed: std::sync::Condvar,
    template: Client,
}

impl Pool {
    fn take(&self) -> Client {
        let mut g = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(c) = g.0.pop() {
                return c;
            }
            if g.1 < PARALLEL {
                g.1 += 1;
                return self.template.sibling();
            }
            g = self.freed.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn give(&self, c: Client) {
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .push(c);
        self.freed.notify_one();
    }
}

/// Serves MCP over newline-delimited JSON with the `core` tools (others come with `more_tools`).
pub fn serve(
    input: impl BufRead,
    output: impl Write + Send,
    client: Client,
) -> std::io::Result<()> {
    serve_with(input, output, client, ToolGroups::default())
}

/// Serves MCP over newline-delimited JSON. Tool calls run in parallel (a model's parallel tool calls really
/// are), answered as each ends; the browser keeps one page's calls in order. `groups` are the tools listed to
/// start with; `more_tools` turns on others and tells the client its list changed.
pub fn serve_with(
    mut input: impl BufRead,
    output: impl Write + Send,
    client: Client,
    groups: ToolGroups,
) -> std::io::Result<()> {
    if look_now() {
        eprintln!("timing overrides: PUROWSER_MCP_LOOK_NOW");
    }
    // Speculative workflows' tools are listed (with the core ones, from the start) only when this server was started
    // with them: the client then asks the browser for the feature. Otherwise nothing here knows of them.
    let groups = Mutex::new(if speculative(&client) {
        groups.with_speculative()
    } else {
        groups
    });
    let seen = Mutex::new(Seen::default());
    let out = Mutex::new(output);
    let send = |msg: &Value| write_msg(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), msg);
    let pool = Pool {
        template: client.sibling(),
        idle: Mutex::new((vec![client], 1)),
        freed: Default::default(),
    };
    std::thread::scope(|scope| {
        let mut line = String::new();
        while pw_protocol::envelope::read_limited(&mut input, &mut line, 16 << 20)? {
            if line.trim().is_empty() {
                continue;
            }
            let Ok(msg) = pw_protocol::js::from_js::<Value>(&line) else {
                send(
                    &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}),
                )?;
                continue;
            };
            // Notifications (no id) need no answer.
            let Some(id) = msg.get("id").cloned() else {
                continue;
            };
            let method = msg["method"].as_str().unwrap_or_default();
            let mut params = msg.get("params").cloned().unwrap_or(Value::Null);
            // What `more_tools` turned on before the call it passes on.
            let mut passed_on: Option<Vec<String>> = None;
            if method == "tools/call" && params["name"] == MORE_TOOLS {
                let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
                let (result, on) = more_tools(
                    &mut groups.lock().unwrap_or_else(|e| e.into_inner()),
                    &arguments,
                );
                // The change first: a client that fetches the list again before acting on the answer sees it.
                if !on.is_empty() {
                    send(&json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}))?;
                }
                // With a tool to call, what that tool answers is the answer; it runs beside the others below.
                match to_pass_on(&arguments).filter(|_| result["isError"] == false) {
                    Some(call) => (params, passed_on) = (call, Some(on)),
                    None => {
                        send(&json!({"jsonrpc": "2.0", "id": id, "result": result}))?;
                        continue;
                    }
                }
            }
            if method == "tools/call" {
                let mut client = pool.take();
                let (pool, send, groups, seen) = (&pool, &send, &groups, &seen);
                scope.spawn(move || {
                    HINTS.with(|v| v.borrow_mut().clear());
                    let mut result = match &passed_on {
                        Some(_) => call_passed_on(&mut client, &params),
                        None => call_tool(&mut client, &params),
                    };
                    let hints = HINTS.with(|v| std::mem::take(&mut *v.borrow_mut()));
                    let (on, brought) = turn_on_for(&mut client, hints, groups, seen);
                    let mut notes: Vec<String> = passed_on
                        .into_iter()
                        .flatten()
                        .map(|came| format!("{TURNED_ON}{came}"))
                        .chain(brought)
                        .collect();
                    if notes.iter().any(|n| n.starts_with(TURNED_ON)) {
                        notes.push(NOT_LISTED.to_string());
                    }
                    notes.extend(run_notes(&mut client));
                    if !notes.is_empty() {
                        let said = format!("({})", notes.join("; "));
                        match result["content"][0]["text"].as_str() {
                            Some(text) => {
                                result["content"][0]["text"] = Value::String(format!("{text}\n{said}"));
                            }
                            // (After a picture.)
                            None => {
                                if let Some(content) = result["content"].as_array_mut() {
                                    content.push(json!({ "type": "text", "text": said }));
                                }
                            }
                        }
                    }
                    if !on.is_empty() {
                        let _ = send(&json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
                    }
                    let _ = send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
                    // A blocked writer must hold its slot too, or queued replies grow without bound.
                    pool.give(client);
                });
                continue;
            }
            let reply = match method {
                "initialize" => Ok(initialize(
                    &params,
                    &groups.lock().unwrap_or_else(|e| e.into_inner()),
                )),
                "ping" => Ok(json!({})),
                "tools/list" => Ok(
                    json!({ "tools": tools_in(&groups.lock().unwrap_or_else(|e| e.into_inner())) }),
                ),
                _ => Err(json!({"code": -32601, "message": format!("method not found: {method}")})),
            };
            let msg = match reply {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
            };
            send(&msg)?;
        }
        Ok(())
    })
}

fn write_msg(out: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    writeln!(out, "{msg}")?;
    out.flush()
}

/// What a tool call showed about the task, for turning tool groups on by themselves (`more_tools` without the
/// model asking). Set by tools on the thread that runs the call.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Hint {
    /// A page loaded at this URL (its site's saved workflows are worth knowing).
    Opened(String),
    /// A call was refused on a page that isn't the agent's (a user's tab).
    Forbidden,
    /// The page has what only a group's tools handle: a password field or a code to enter (`credentials`), a file
    /// field (`files`), an open dialog (`dialogs`).
    Needs(&'static str),
}

thread_local! {
    static HINTS: std::cell::RefCell<Vec<Hint>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn hint(h: Hint) {
    HINTS.with(|v| v.borrow_mut().push(h));
}

/// What the session saw so far (`Hint`s), across the parallel calls.
#[derive(Default)]
struct Seen {
    /// Pages opened, newest last (a few): a second one like an earlier one suggests a background run.
    opened: Vec<String>,
    /// The URL shapes a background run was suggested for: each once.
    suggested: std::collections::BTreeSet<String>,
}

/// How many opened pages are kept to compare with.
const OPENED_KEPT: usize = 40;

/// A URL as compared: its origin, path segments and query pairs.
type UrlParts = (String, Vec<String>, Vec<(String, String)>);

/// `a` and `b` are pages of one kind, as items of a list are: the same origin and path but for one segment, or the same
/// path and query names with other values, where what differs holds a digit (an id: `item/7`, `sharp-objects_997`,
/// `?id=3`; two docs pages aren't items). Then the template, the part that differs as `{…}`.
fn same_shape(a: &str, b: &str) -> Option<String> {
    let split = |u: &str| -> Option<UrlParts> {
        let (scheme, rest) = u.split_once("://")?;
        let rest = rest.split('#').next().unwrap_or_default();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut segs = path.split('/');
        let host = segs.next()?.to_string();
        let segs: Vec<String> = segs.map(str::to_string).collect();
        let query = query
            .split('&')
            .filter(|kv| !kv.is_empty())
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                (k.to_string(), v.to_string())
            })
            .collect();
        Some((format!("{scheme}://{host}"), segs, query))
    };
    let (oa, sa, qa) = split(a)?;
    let (ob, sb, qb) = split(b)?;
    if oa != ob || sa.len() != sb.len() || a == b {
        return None;
    }
    let differ: Vec<usize> = (0..sa.len()).filter(|&i| sa[i] != sb[i]).collect();
    let id = |x: &str, y: &str| {
        x.chars().any(|c| c.is_ascii_digit()) && y.chars().any(|c| c.is_ascii_digit())
    };
    let names = |q: &[(String, String)]| q.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
    let query_template = |q: &[(String, String)], other: &[(String, String)]| -> String {
        q.iter()
            .zip(other)
            .map(|((k, v), (_, w))| {
                if v == w {
                    format!("{k}={v}")
                } else {
                    format!("{k}={{…}}")
                }
            })
            .collect::<Vec<_>>()
            .join("&")
    };
    let path = |segs: &[String], at: Option<usize>| -> String {
        segs.iter()
            .enumerate()
            .map(|(i, s)| {
                if Some(i) == at {
                    "{…}".to_string()
                } else {
                    s.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    match differ.as_slice() {
        // One segment differs (and not an empty one: a path and its directory aren't items of a list).
        [i] if id(&sa[*i], &sb[*i]) && qa == qb => {
            let q = if qa.is_empty() {
                String::new()
            } else {
                format!("?{}", query_template(&qa, &qb))
            };
            Some(format!("{oa}/{}{q}", path(&sa, Some(*i))))
        }
        // The same path, the same query names, other values.
        [] if !qa.is_empty()
            && names(&qa) == names(&qb)
            && qa
                .iter()
                .zip(&qb)
                .any(|((_, v), (_, w))| v != w && id(v, w)) =>
        {
            Some(format!(
                "{oa}/{}?{}",
                path(&sa, None),
                query_template(&qa, &qb)
            ))
        }
        _ => None,
    }
}

/// After a call: the groups its hints turn on, and what to tell the model (appended to the answer). A site with
/// saved workflows has them listed on every load (and the group comes on); the third page read brings `research`;
/// a refusal on a user's tab brings `tabs` (`request_access`).
fn turn_on_for(
    client: &mut Client,
    hints: Vec<Hint>,
    groups: &Mutex<ToolGroups>,
    seen: &Mutex<Seen>,
) -> (Vec<&'static str>, Vec<String>) {
    let mut want = Vec::new();
    let mut notes = Vec::new();
    for h in hints {
        match h {
            Hint::Opened(url) => {
                // A second page of one kind: the rest of such pages can go to a background run.
                {
                    let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
                    let template = s.opened.iter().rev().find_map(|o| same_shape(o, &url));
                    if let Some(t) = template
                        && speculative(client)
                        && s.suggested.insert(t.clone())
                    {
                        notes.push(format!(
                            "a second page like {t}: if more follow, hand them to a background run instead of one by \
                             one: spawn_workflow with these two as `done` and the list's pages as `items_from`"
                        ));
                    }
                    if !s.opened.contains(&url) {
                        s.opened.push(url.clone());
                        if s.opened.len() > OPENED_KEPT {
                            s.opened.remove(0);
                        }
                    }
                }
                let list =
                    client.call::<m::WorkflowList>(&m::WorkflowListParams { url: Some(url) });
                if let Ok(list) = list
                    && !list.workflows.is_empty()
                {
                    // With what each takes and whether it changes something, so a run needs no look at the list
                    // first: `x-find-post(handle, text) · sends`.
                    let names: Vec<String> = list
                        .workflows
                        .iter()
                        .map(|w| {
                            let mut s = w.name.clone();
                            if !w.params.is_empty() {
                                s.push_str(&format!("({})", w.params.join(", ")));
                            }
                            if w.side_effects {
                                s.push_str(" · changes something");
                            }
                            if w.set_aside {
                                s.push_str(" · set aside (it kept diverging)");
                            }
                            if !w.description.is_empty() {
                                let d: String = w.description.chars().take(80).collect();
                                s.push_str(&format!(" — {d}"));
                            }
                            s
                        })
                        .collect();
                    notes.push(format!(
                        "your saved workflows for this page: {} (run_workflow runs one, with its parameters)",
                        names.join("; ")
                    ));
                    want.push("workflows");
                }
            }
            Hint::Forbidden => want.push("tabs"),
            Hint::Needs(group) => want.push(group),
        }
    }
    let mut g = groups.lock().unwrap_or_else(|e| e.into_inner());
    let mut on = Vec::new();
    for name in want.into_iter().filter_map(group) {
        let adds = g.adds(name);
        if !g.add(name) || adds.is_empty() {
            continue;
        }
        let why = match name {
            "tabs" => " (request_access asks the user for one of their tabs)",
            _ => "",
        };
        notes.push(format!("{TURNED_ON}{name}: {}{why}", adds.join(", ")));
        on.push(name);
    }
    (on, notes)
}

/// What any MCP client is told up front: how to work, and what Purowser can do that a model wouldn't guess. It names the
/// tools that are listed with `groups` on, and beside them only groups and how they come on: told to click and given no
/// tool to click with, models turned on one group after another to look for it.
fn instructions(groups: &ToolGroups) -> String {
    let code = groups.0.contains(&"code");
    let how = if code {
        "open_page answers when the page is ready, with its elements ([ref] numbers) or its content (then=read). \
         run_script acts on pages: one program does every step you can foresee (fields, buttons, the pages after \
         them), in a tab you have (browser.page with its id) or one it opens, and gives back the answer, not the \
         page. Calls on different tabs run in parallel: make independent calls in one turn. open_page gives back a \
         tab you already have for that URL: never reopen pages, keep a tab per site and go on in it (page.navigate)."
    } else {
        "Calls on different tabs run in parallel: make independent calls in one turn (open several pages, read \
         several pages). open_page answers when the page is ready, with its elements ([ref] numbers) or its content \
         (then=read); act on refs with click / type / select / check / press. open_page gives back a tab you already \
         have for that URL: never reopen pages, keep a tab per site and navigate it."
    };
    let only_read = if code {
        "several in one script (Promise.all), giving back only what you looked for."
    } else {
        "read_pages (a few, in one call)."
    };
    let many = if groups.0.contains(&SPECULATIVE) {
        " For many of one kind (a list's items), spawn_workflow: they are read in the background, outside your \
         context, and only each one's result comes back."
    } else {
        ""
    };
    let (beyond, one_by_one, script) = if code {
        (
            "What else there is, by group, each off until more_tools turns it on (it calls their tools too):",
            "core (a tool for each single step, and a picture of the page that you see), ",
            "",
        )
    } else {
        (
            "What it can do beyond pages and actions, by group (more_tools turns on one that is off, and calls its tools):",
            "",
            "script (run_script), ",
        )
    };
    format!(
        "Drive the Purowser browser. You see and act only on your own tabs; they run in the background and the user \
         keeps browsing undisturbed.\n\
         How to work: plan first (the steps and what each needs; get what you'll enter or send before opening where \
         it goes). {how}\n\
         Tabs cost the user memory: one tab for one line of work, taken on to the next address; close a tab when you \
         are done with it (close_page; one left alone sleeps by itself), and before your final answer close the tabs \
         you opened, except one the user should see (say so).\n\
         Pages you only need to read: {only_read}{many}\n\
         {beyond} {one_by_one}research (site_files: a site's llms.txt / sitemap.xml, read these before crawling \
         docs; extract: tables, lists, forms, JSON-LD, images), files (save_file, copy_image + paste: an image into \
         any message or post), network (a page's own data requests), workflows (learn_workflow / run_workflow: \
         repeat a task fast), {script}notes (what a site needs; a `ready` note makes loads wait for content), tabs \
         (the user's tabs, sleeping tabs). Some come on with a page that needs them: credentials with a password \
         field, a code to enter or a security check (sign_in_field / ask_user_to_fill: sign-ins and secrets, never \
         typed by you; ask_user_help: the user does it in your tab), files with a file field (upload), dialogs with \
         an open dialog.\n\
         Hard-to-undo steps (post, send, buy, delete) only when the task asks for exactly that."
    )
}

/// Whether this server's client asks for speculative workflows (`purowser-mcp --speculative-workflows`).
fn speculative(client: &Client) -> bool {
    client.has_feature(pw_protocol::features::SPECULATIVE_WORKFLOWS)
}

fn initialize(params: &Value, groups: &ToolGroups) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = MCP_VERSIONS
        .iter()
        .find(|v| **v == asked)
        .unwrap_or(&MCP_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": true } },
        "serverInfo": { "name": "purowser", "version": pw_version::VERSION },
        "instructions": instructions(groups),
    })
}

// ── Tools ───────────────────────────────────────────────────────────────────────────────────────────────────────

/// What an action aims at: a `ref` from `view`, or a CSS selector as a fallback.
#[derive(Debug, Deserialize, JsonSchema)]
struct TargetArgs {
    /// Element ref from the latest `view`.
    #[serde(rename = "ref", default)]
    node: Option<u32>,
    /// CSS selector, when no ref fits.
    #[serde(default)]
    selector: Option<String>,
}

impl TargetArgs {
    fn target(&self) -> Result<Target, RpcError> {
        match (self.node, &self.selector) {
            (Some(r), _) => Ok(Target::Ref(NodeRef(r))),
            (None, Some(s)) => Ok(Target::Selector(s.clone())),
            (None, None) => Err(invalid("give `ref` or `selector`")),
        }
    }
}

/// Words to look for; an empty string is none.
fn words<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.filter(|w| !w.trim().is_empty()))
}

/// Headers as a list of `{name, value}`, or as most code writes them: `{"Accept": "application/json"}`.
fn headers<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<pw_protocol::net::Header>, D::Error> {
    use serde::de::Error;
    match Value::deserialize(d)? {
        Value::Null => Ok(vec![]),
        Value::Object(map) => map
            .into_iter()
            .map(|(name, value)| match value {
                Value::String(s) => Ok(pw_protocol::net::Header::new(name, s)),
                Value::Number(n) => Ok(pw_protocol::net::Header::new(name, n.to_string())),
                _ => Err(D::Error::custom(format!(
                    "header `{name}`: its value is a text"
                ))),
            })
            .collect(),
        list => serde_json::from_value(list).map_err(D::Error::custom),
    }
}

/// A call that can't be run as it was given: its arguments, or a tool that isn't there. (The browser's own
/// `invalid_request`, of a page that isn't open for one, isn't marked so.)
fn invalid(msg: &str) -> RpcError {
    RpcError::new(pw_protocol::ErrorKind::InvalidRequest, msg).with(AS_GIVEN, true)
}

const AS_GIVEN: &str = "as_given";

#[derive(Deserialize, JsonSchema)]
struct OpenArgs {
    /// URL or search text.
    url: String,
    /// `view` (default: elements with refs), `read` (content) or `none`.
    #[serde(default)]
    then: Option<String>,
    /// Words (or a heading) to look for: the parts of the page with them (as `read` with find), or with
    /// `then: view` the elements with them (as `view` with find).
    #[serde(default, deserialize_with = "words")]
    find: Option<String>,
    /// A new tab even if one of yours shows this URL.
    #[serde(default)]
    new: bool,
    /// Seconds without a call before the tab sleeps (default 600).
    #[serde(default)]
    sleep_after: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct SleepAfterArgs {
    page: String,
    /// Seconds without a call from you after which the tab sleeps; null or absent: never on a timer.
    #[serde(default)]
    secs: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct PageArgs {
    /// Page id from `open_page` / `list_pages`.
    page: String,
}

#[derive(Deserialize, JsonSchema)]
struct ScreenshotArgs {
    /// Page id from `open_page` / `list_pages`.
    page: String,
    /// The whole page from top to bottom, not only the viewport.
    #[serde(default)]
    full: bool,
    /// The file's name: a `.png` or a `.jpg`.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct NavigateArgs {
    page: String,
    url: String,
    /// `view` (default), `read` or `none`.
    #[serde(default)]
    then: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ViewArgs {
    page: String,
    /// Max bytes (default 12000; 0: all); on-screen elements first.
    #[serde(default)]
    budget_bytes: Option<u64>,
    /// Only what changed since your last view (cheaper after an action).
    #[serde(default)]
    changes: bool,
    /// Words: only the elements with them in their name or heading (a heading: its section's elements), and text on
    /// the page with them (a message, a label: given a ref, to hover for the controls it shows, or to click).
    #[serde(default, deserialize_with = "words")]
    find: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ReadArgs {
    page: String,
    /// `markdown` (default; menus and footers dropped) or `text`.
    #[serde(default)]
    format: Option<String>,
    /// Max bytes (default 20000; 0: all).
    #[serde(default)]
    max_bytes: Option<u64>,
    /// Words: only the parts with them (table rows with their header, under their heading). A heading: its section.
    #[serde(default, deserialize_with = "words")]
    find: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SecretArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
}

#[derive(Deserialize, JsonSchema)]
struct HelpArgs {
    page: String,
    /// What the user should do there, in a few words ("solve the security check", "sign in to your account").
    reason: String,
}

#[derive(Deserialize, JsonSchema)]
struct BlockArgs {
    /// Any of `image`, `font`, `media`, `tracker`; empty: block nothing.
    kinds: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CredentialFillArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    field: pw_protocol::methods::CredentialField,
    /// Default: the page's site.
    #[serde(default)]
    site: Option<String>,
    /// Which saved sign-in, when the site has several.
    #[serde(default)]
    username: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SaveSignInArgs {
    /// The site (`github.com`): its subdomains share it.
    site: String,
    username: String,
    /// One you already know (an account you made). Never the user's: they save theirs themselves.
    password: String,
}

#[derive(Deserialize, JsonSchema)]
struct ClickArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    /// Double click.
    #[serde(default)]
    double: bool,
    /// Send it: after the first click showed what goes out and it matches the task.
    #[serde(default)]
    confirm: bool,
    /// `read` (the page's content) or `view` (its elements) after it, in this answer; with words (`read Version`)
    /// only the parts with them. Default: what changed.
    #[serde(default)]
    then: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct NotesArgs {
    /// `list` (your notes for `page`, or all), `add` (with `note`) or `delete` (with `id`).
    action: String,
    #[serde(default)]
    page: Option<String>,
    /// A structured note: scope, kind, optional target / action / rule, reason. No free text. `target` can be
    /// `{"ref": N}` from your latest `view` of `page`.
    #[serde(default)]
    note: Option<pw_protocol::notes::NoteSpec>,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ExtractArgs {
    page: String,
    /// Any of tables, lists, forms, jsonld, meta, images (default: all but images).
    #[serde(default)]
    kinds: Vec<m::ExtractKind>,
    /// Only inside this element: a ref…
    #[serde(rename = "ref", default)]
    node: Option<u32>,
    /// …or a CSS selector.
    #[serde(default)]
    selector: Option<String>,
    /// Max items per kind and rows per table (default 50).
    #[serde(default)]
    max_items: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct DragArgs {
    page: String,
    /// What to drag: a ref…
    #[serde(rename = "ref", default)]
    from_ref: Option<u32>,
    /// …or a CSS selector.
    #[serde(default)]
    from_selector: Option<String>,
    /// Where to drop it: a ref…
    #[serde(default)]
    to_ref: Option<u32>,
    /// …or a CSS selector.
    #[serde(default)]
    to_selector: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct WaitArgs {
    page: String,
    /// Text…
    #[serde(default)]
    text: Option<String>,
    /// …or a CSS selector.
    #[serde(default)]
    selector: Option<String>,
    /// Disappear instead.
    #[serde(default)]
    gone: bool,
    /// Seconds (default 10, max 60).
    #[serde(default)]
    timeout_s: Option<f64>,
    /// After it appeared: `view` (elements with refs), `read` (content) or `none` (default).
    #[serde(default)]
    then: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ScriptArgs {
    /// JavaScript; top-level `await` (await every call). Pages: `await browser.open(url, {reuse: true})`, or a page
    /// you have: `browser.page("p1.2")`. Elements: `await page.find(role, name)` → `{ref, role, name, value}` (exact
    /// name, else containing it; throws with the names there are), `page.findAll(role, name?)`,
    /// `page.exists(role, name)`. Acting (a node, a ref like `114` or a CSS selector): `click`, `dblclick`, `type(t,
    /// text, {submit: true})`, `fill(t, value)`, `select(t, label)`, `check(t, bool)`, `press(key)` or `press(t, key)`, `hover`,
    /// `scroll(t?)`, `navigate(url)`, `back()`. After a pick or click loads another page, an element from before
    /// is found again if exactly one has its role and name (or, renamed, its id); `setTimeout` waits, `waitFor` waits
    /// only as long as the page does. Reading: `page.read("markdown")` (what the read tool gives: links, table rows),
    /// `page.read()` (all the text, plain: no links, no rows), `page.read({find: words})`, `page.view({find})`,
    /// `page.extract("tables")`, `page.waitFor(text)`, `page.waitForSelector(css)`. Into a file of yours, not through your
    /// answer: `(await browser.save("rows.csv", text)).path` (much text, a long list), `(await page.screenshot({full: true,
    /// name: "a.png"})).path`. A button that sends, posts,
    /// buys or deletes throws `e.kind == "needs_confirmation"`: check `e.data.preview`, then `click(t, {confirm:
    /// e.data.confirm})`. Errors are `PurowserError` with `kind`. Pages in parallel: `Promise.all` (they load a few at a
    /// time, at a pace the site can take). Give back
    /// `result(value)`; `log(...)` lines come back too; `args` is what you passed.
    source: String,
    /// Passed to the script as `args`.
    #[serde(default)]
    args: Option<serde_json::Value>,
    /// Seconds (default 60, max 600).
    #[serde(default)]
    timeout_s: Option<f64>,
    /// Pages it may open or navigate (default 50, max 500).
    #[serde(default)]
    max_navigations: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct NetworkArgs {
    /// Reload `page` once and record its requests again, also on sites whose traffic is otherwise sealed (read from
    /// inside the browser); the page stays watched afterwards. Needs network contents on (network_settings).
    #[serde(default)]
    capture: bool,
    /// `true`: read what `page` requests from now on (after a press, while you type) from inside the browser, also
    /// on sites whose traffic is otherwise sealed, without reloading it. `false` stops. Needs network contents on
    /// (network_settings).
    #[serde(default)]
    watch: Option<bool>,
    /// One request in full (headers, bodies) by its number from the list.
    #[serde(default)]
    id: Option<u64>,
    /// Only this page's requests.
    #[serde(default)]
    page: Option<String>,
    /// Only URLs containing this (`*` stands for any characters).
    #[serde(default)]
    url: Option<String>,
    /// Only `pending`, `held`, `done` or `failed` ones.
    #[serde(default)]
    state: Option<pw_protocol::net::ExchangeState>,
    /// Only requests after this number (from the end of the previous list).
    #[serde(default)]
    since: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum InterceptDo {
    /// Hold matching requests until you decide (resolve_request).
    Hold,
    /// Fail them like a network error.
    Drop,
    /// Answer them yourself (mock_status, mock_body, headers).
    Mock,
    /// Change them (headers, remove_headers, body), then send them on.
    Modify,
    /// Remove rule `id`.
    Remove,
    /// List your rules.
    List,
}

#[derive(Deserialize, JsonSchema)]
struct InterceptArgs {
    action: InterceptDo,
    /// URL glob (`*` any run, `?` one character), e.g. `https://api.example.com/v1/*`. All URLs when absent.
    #[serde(default)]
    url: Option<String>,
    /// Only this method (`POST`).
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    mock_status: Option<u16>,
    #[serde(default)]
    mock_body: Option<String>,
    /// Headers to set (`modify`) or to answer with (`mock`).
    #[serde(default, deserialize_with = "headers")]
    headers: Vec<pw_protocol::net::Header>,
    #[serde(default)]
    remove_headers: Vec<String>,
    /// New request body (`modify`).
    #[serde(default)]
    body: Option<String>,
    /// Rule to remove.
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ResolveDo {
    /// Send it on (with any changes given).
    Continue,
    Drop,
    /// Answer it yourself.
    Mock,
}

#[derive(Deserialize, JsonSchema)]
struct ResolveArgs {
    /// The held request's number.
    id: u64,
    decision: ResolveDo,
    /// `continue`: new path and query (same server).
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    method: Option<String>,
    /// `continue`: headers to set; `mock`: response headers.
    #[serde(default, deserialize_with = "headers")]
    headers: Vec<pw_protocol::net::Header>,
    #[serde(default)]
    remove_headers: Vec<String>,
    /// `continue`: new request body; `mock`: response body.
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    mock_status: Option<u16>,
    /// Send it on changed: after the first try showed what would go and it matches the task. Only a changed request
    /// that isn't a read (not a GET) needs it.
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ReplayArgs {
    /// The captured request's number.
    id: u64,
    #[serde(default)]
    method: Option<String>,
    /// New path and query (same server).
    #[serde(default)]
    url: Option<String>,
    #[serde(default, deserialize_with = "headers")]
    headers: Vec<pw_protocol::net::Header>,
    #[serde(default)]
    remove_headers: Vec<String>,
    #[serde(default)]
    body: Option<String>,
    /// Send it: after the first try showed what would go and it matches the task. Only a request that isn't a read
    /// (not a GET) needs it.
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize, JsonSchema)]
struct WorkflowsArgs {
    /// One workflow in full (its steps) by name.
    #[serde(default)]
    name: Option<String>,
    /// Only those that apply to this page URL.
    #[serde(default)]
    url: Option<String>,
    /// Delete the workflow `name`.
    #[serde(default)]
    delete: bool,
}

#[derive(Deserialize, JsonSchema)]
struct LearnWorkflowArgs {
    /// The workflow's name.
    name: String,
    /// The page you did the task on.
    page: String,
    /// The values you used (e.g. `{"user": "alice"}`): they become parameters.
    #[serde(default)]
    inputs: std::collections::BTreeMap<String, String>,
    /// Values you read on the page and used (the post you looked for, the result you picked): they tell which of
    /// the page's lists the workflow is about.
    #[serde(default)]
    examples: Vec<String>,
    /// To repair a workflow whose run diverged: its name. Do the rest of the task by hand on the run's page first;
    /// the draft keeps the steps before the one that diverged and puts what you did in its place.
    #[serde(default)]
    base: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct RunWorkflowArgs {
    name: String,
    /// Values for the workflow's parameters.
    #[serde(default)]
    params: std::collections::BTreeMap<String, Value>,
    /// The `state` a paused run returned, to go on from there.
    #[serde(default)]
    resume: Option<pw_protocol::workflow::RunState>,
    /// The answer to the question it paused on (for a choice: its index).
    #[serde(default)]
    answer: Option<Value>,
    /// Run steps that change something outside the page (posting, buying) without stopping before them.
    #[serde(default)]
    allow_side_effects: bool,
    /// After `unknown_outcome`: you checked and that step's effect is there; the run goes on after it.
    #[serde(default)]
    it_happened: bool,
    /// Only these fields of the result's items (e.g. ["title", "url"]).
    #[serde(default)]
    fields: Option<Vec<String>>,
    /// At most this many items of each list in the result.
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SpawnWorkflowArgs {
    /// The steps, as the tool describes them (a draft: not saved).
    #[serde(default)]
    spec: Option<serde_json::Map<String, Value>>,
    /// Or a saved workflow.
    #[serde(default)]
    name: Option<String>,
    /// The remaining items: each one's parameters.
    #[serde(default)]
    items: Vec<std::collections::BTreeMap<String, Value>>,
    /// Or the list pages' ids (every page of the list you opened): their links like your 2 done URLs become the
    /// items.
    #[serde(default, deserialize_with = "one_or_many")]
    items_from: Vec<String>,
    /// The 2 items you did by hand: they run first, and what you got must be in their results. Give what defines
    /// an item (a name, a price), not what changes on every visit.
    #[serde(default)]
    done: Vec<pw_protocol::workflow::DoneItem>,
    /// Answer with the results (waits up to 60 s). Without it you go on, and a later answer says when it stopped.
    #[serde(default)]
    wait: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RunAction {
    Cancel,
    Resume,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BackgroundRunArgs {
    run: String,
    /// Wait (up to 60 s) for it to stop.
    #[serde(default)]
    wait: bool,
    /// Only the items that changed since this (`cursor` of an earlier answer).
    #[serde(default)]
    cursor: Option<u64>,
    #[serde(default)]
    action: Option<RunAction>,
}

/// A list of texts, or one text alone (a model with one list page writes `"p1.2"`, not `["p1.2"]`).
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Option::<Either>::deserialize(d)? {
        Some(Either::One(s)) => vec![s],
        Some(Either::Many(v)) => v,
        None => vec![],
    })
}

/// `spawn_workflow` `items_from`: the links of page `list` like the two done items' URLs (the one parameter that holds a
/// URL), in the page's order, without the done ones; and what to tell the agent (how many, the template, the first and
/// last), since links of that shape elsewhere on the page come too.
fn items_from_page(
    c: &mut Client,
    lists: &[String],
    done: &[pw_protocol::workflow::DoneItem],
) -> Result<(Vec<std::collections::BTreeMap<String, Value>>, String), RpcError> {
    let list = lists.join(", ");
    let list = list.as_str();
    let [one, two, ..] = done else {
        return Err(invalid(
            "items_from needs your 2 done items: their URLs say which links are the items",
        ));
    };
    let url_of = |d: &pw_protocol::workflow::DoneItem, k: &str| {
        d.params.get(k).and_then(Value::as_str).map(str::to_string)
    };
    let found: Vec<(String, String)> = one
        .params
        .keys()
        .filter_map(|k| {
            let (a, b) = (url_of(one, k)?, url_of(two, k)?);
            same_shape(&a, &b).map(|t| (k.clone(), t))
        })
        .collect();
    let [(param, template)] = found.as_slice() else {
        return Err(invalid(
            "items_from: one parameter of your done items must hold their URLs, two pages of one kind \
             (…/item/7, …/item/9)",
        ));
    };
    if one.params.len() > 1 {
        return Err(invalid(&format!(
            "items_from fills only `{param}`, and the workflow takes more parameters: pass `items`"
        )));
    }
    let pages = c.call::<m::PageList>(&m::PageListParams::default())?;
    let first = url_of(one, param).unwrap_or_default();
    let second = url_of(two, param).unwrap_or_default();
    // Every list page's links, in the pages' order and each page's own.
    let mut links: Vec<String> = vec![];
    for id in lists {
        let here = pages
            .pages
            .iter()
            .find(|p| p.page.0 == *id)
            .map(|p| p.url.clone())
            .ok_or_else(|| invalid(&format!("no page {id} of yours")))?;
        let origin = here
            .split_once("://")
            .map(|(s, r)| format!("{s}://{}", r.split('/').next().unwrap_or_default()))
            .unwrap_or_default();
        let tree = c.call::<m::TreeView>(&m::TreeViewParams {
            now: false,
            keys: false,
            page: page(id.clone()),
            budget_bytes: Some(0),
            since: None,
            peek: true,
            find: None,
        })?;
        for n in &tree.nodes {
            let Some(u) = n.url.as_deref().filter(|_| n.role == "link") else {
                continue;
            };
            // Same-site links come as paths.
            let u = if u.starts_with('/') {
                format!("{origin}{u}")
            } else {
                u.to_string()
            };
            let fits = u == first
                || u == second
                || same_shape(&first, &u).as_deref() == Some(template.as_str());
            if fits && !links.contains(&u) {
                links.push(u);
            }
        }
    }
    if !links.contains(&first) || !links.contains(&second) {
        return Err(invalid(&format!(
            "your done items' URLs aren't both links on {list}: open the list they came from, or pass `items`"
        )));
    }
    let items: Vec<String> = links
        .into_iter()
        .filter(|u| *u != first && *u != second)
        .collect();
    let (Some(a), Some(z)) = (items.first(), items.last()) else {
        return Err(invalid(&format!(
            "no other links like {template} on {list}"
        )));
    };
    let note = format!(
        "{} from {list}'s links like {template}: first {a}, last {z}; links of that shape elsewhere on the page come \
         too, so check the count",
        items.len()
    );
    let items = items
        .into_iter()
        .map(|u| [(param.clone(), Value::String(u))].into_iter().collect())
        .collect();
    Ok((items, note))
}

/// A draft's `name` and `scope` for `workflow.spawn`: the name as given when it is one (letters, digits, `-`, `_`), else
/// made one ("mystery stock" → "mystery-stock"; none → "draft"); a missing scope is the host of `url` (an item's).
fn draft_labels(spec: &mut serde_json::Map<String, Value>, url: Option<&str>) {
    let given = spec.get("name").and_then(Value::as_str).unwrap_or_default();
    let mut name: String = given
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    if name.trim_matches('-').is_empty() {
        name = "draft".into();
    }
    spec.insert("name".into(), Value::String(name));
    if !spec.contains_key("scope")
        && let Some(host) = url
            .and_then(|u| u.split_once("://"))
            .and_then(|(_, r)| r.split(['/', '?', '#']).next())
            .map(|h| h.rsplit_once(':').map_or(h, |(h, _)| h))
            .filter(|h| !h.is_empty())
    {
        spec.insert("scope".into(), json!({ "origin": host }));
    }
}

/// What a script's run came to: what it passed to `result()`, and its log.
fn script_words(r: &m::ScriptRunResult) -> String {
    let result = script_result_text(&r.result);
    let mut out = format!(
        "result:{}{result}\n({} actions, {} navigations, {} ms)",
        if result.contains('\n') { "\n" } else { " " },
        r.actions,
        r.navigations,
        r.duration_ms
    );
    if !r.logs.is_empty() {
        out.push_str(&format!("\nlog:\n{}", r.logs.join("\n")));
    }
    out
}

/// What a script passed to `result()`, as the model reads it: a page's view or read written as the `view` and `read`
/// tools write them (their JSON says the same at several times the size: every node's fields, its state, escaped
/// line breaks), a text as itself, anything else as JSON with any view or read inside it written out the same way.
fn script_result_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        // Several texts (or looks) as texts too: inside JSON every line break would be escaped.
        Value::Array(a)
            if a.len() > 1
                && a.iter().any(|x| {
                    x.as_str().is_some_and(|s| s.contains('\n')) || look_text(x).is_some()
                }) =>
        {
            let parts = a
                .iter()
                .enumerate()
                .map(|(i, x)| format!("— {} of {} —\n{}", i + 1, a.len(), script_result_text(x)));
            parts.collect::<Vec<_>>().join("\n\n")
        }
        _ => look_text(v).unwrap_or_else(|| {
            serde_json::to_string(&with_looks_written(v.clone())).unwrap_or_default()
        }),
    }
}

/// A `tree.view` or `tree.read` result (as a script got it) written as the tools write it; `None` for anything else.
fn look_text(v: &Value) -> Option<String> {
    let o = v.as_object()?;
    if !o.contains_key("state") {
        return None;
    }
    if o.contains_key("nodes") {
        let t: m::TreeViewResult = serde_json::from_value(v.clone()).ok()?;
        return Some(render_tree(&t));
    }
    if o.contains_key("text") {
        let r: m::TreeReadResult = serde_json::from_value(v.clone()).ok()?;
        return Some(render_read(&r, None, PART_BY_READ));
    }
    None
}

fn with_looks_written(v: Value) -> Value {
    if let Some(t) = look_text(&v) {
        return Value::String(t);
    }
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(with_looks_written).collect()),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, x)| (k, with_looks_written(x)))
                .collect(),
        ),
        x => x,
    }
}

/// The most of a background run's results an answer carries (bytes of JSON): past it, texts are cut.
const RESULTS_BUDGET: usize = 8_000;

/// A background run's status as the agent gets it. Every item's result comes back here: a workflow that returns whole
/// pages would put them all in the model's context, the opposite of what a background run is for. Past
/// `RESULTS_BUDGET`, texts are cut to fit, and the answer says so.
fn fit_results(s: &pw_protocol::workflow::BatchStatus) -> Value {
    let all = serde_json::to_string(&s.items).map_or(0, |t| t.len());
    let mut out = serde_json::to_value(s).unwrap_or_default();
    if all <= RESULTS_BUDGET {
        return out;
    }
    let texts = s
        .items
        .iter()
        .filter(|i| matches!(i.result, Some(Value::String(_))))
        .count()
        .max(1);
    let each = (RESULTS_BUDGET / texts).max(160);
    for item in out["items"].as_array_mut().into_iter().flatten() {
        if let Some(t) = item["result"].as_str()
            && t.chars().count() > each
        {
            let cut: String = t.chars().take(each).collect();
            item["result"] = Value::String(format!("{cut}…"));
        }
    }
    out["note"] = Value::String(format!(
        "results cut to fit ({} KB in all): end the workflow with only the values you need (match them from the \
         page), cancel this run if it still goes, and spawn again",
        all / 1024
    ));
    out
}

/// Background runs this server spawned or resumed and hasn't yet told the agent the end of: one line in the agent's
/// next answer says when one stopped (MCP clients don't hand pushed events to the model).
static WATCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Lines for runs that stopped since the agent last heard: each said once.
fn run_notes(client: &mut Client) -> Vec<String> {
    let runs = WATCHED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut notes = Vec::new();
    for run in runs {
        let Ok(s) = client.call::<m::WorkflowStatus>(&m::WorkflowStatusParams {
            run: run.clone(),
            cursor: Some(u64::MAX),
            wait_ms: None,
        }) else {
            unwatch(&run);
            continue;
        };
        use pw_protocol::workflow::BatchState as S;
        if matches!(s.state, S::Running | S::Queued) {
            continue;
        }
        unwatch(&run);
        let state = serde_json::to_value(s.state).unwrap_or_default();
        notes.push(format!(
            "background run {run} {}: {}/{} done; background_run shows the results",
            state.as_str().unwrap_or_default(),
            s.done,
            s.total
        ));
    }
    notes
}

fn watch(run: &str) {
    let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    if !w.iter().any(|r| r == run) {
        w.push(run.to_string());
    }
}

fn unwatch(run: &str) {
    WATCHED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|r| r != run);
}

/// A workflow's result cut to what the caller asked for: in every object, only `fields` (when it has any of them),
/// and every list to `limit` items (saying how many there were).
fn select_fields(v: Value, fields: Option<&[String]>, limit: Option<usize>) -> Value {
    match v {
        Value::Array(items) => {
            let total = items.len();
            let mut out: Vec<Value> = items
                .into_iter()
                .take(limit.unwrap_or(usize::MAX))
                .map(|i| select_fields(i, fields, limit))
                .collect();
            if out.len() < total {
                out.push(Value::String(format!("… {} more", total - out.len())));
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let keep = fields.filter(|f| f.iter().any(|k| map.contains_key(k)));
            Value::Object(
                map.into_iter()
                    .filter(|(k, v)| {
                        keep.is_none_or(|f| f.contains(k)) || v.is_array() || v.is_object()
                    })
                    .map(|(k, v)| (k, select_fields(v, fields, limit)))
                    .collect(),
            )
        }
        other => other,
    }
}

#[derive(Deserialize, JsonSchema)]
struct SendArgs {
    /// Default GET.
    #[serde(default)]
    method: Option<String>,
    /// Full URL.
    url: String,
    /// Credentials only as placeholders from `network` (a `Cookie` header with `sid=⟦pw:cookie:…⟧`, an
    /// `Authorization` header with `⟦pw:header:…⟧`).
    #[serde(default, deserialize_with = "headers")]
    headers: Vec<pw_protocol::net::Header>,
    #[serde(default)]
    body: Option<String>,
    /// Send it: after the first try showed what would go and it matches the task. Only a request that isn't a read
    /// (not a GET) needs it.
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize, JsonSchema)]
struct SaveFileArgs {
    /// Your page whose session (cookies) the download uses.
    page: String,
    /// The file's address (http or https), e.g. an image's `src` from `extract` with kinds ["images"].
    url: String,
    /// File name to save as (default: the server's).
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ReadPagesArgs {
    /// Up to 20 URLs, read 8 at a time.
    urls: Vec<String>,
    /// Bytes of content per page (default 6000).
    #[serde(default)]
    max_bytes: Option<u64>,
    /// Only the parts of each page with these words (e.g. ["In stock"], or ["Price", "Born:"] for two facts),
    /// not whole pages: for a fact or two from each of many pages of one kind.
    #[serde(default)]
    find: Option<OneOrMany>,
}

/// A string, or a list of them.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn words(self) -> Vec<String> {
        let all = match self {
            OneOrMany::One(s) => vec![s],
            OneOrMany::Many(v) => v,
        };
        // Finding is case-blind: `Born` and `born` are one search (each was a whole read of every page).
        let mut out: Vec<String> = Vec::new();
        for w in all {
            let w = w.trim().to_string();
            if !w.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&w)) {
                out.push(w);
            }
        }
        out.truncate(4);
        out
    }
}

#[derive(Deserialize, JsonSchema)]
struct SiteFilesArgs {
    /// Any URL of the site (only its scheme and host count).
    url: String,
}

#[derive(Deserialize, JsonSchema)]
struct NetworkSettingsArgs {
    /// Read the network contents of your own tabs, HTTPS included (needed to learn a page's data request). In the
    /// user's own browser this asks them first.
    #[serde(default)]
    contents: Option<bool>,
    /// Decrypt HTTPS in the proxy, only to hold or change HTTPS requests: some sites refuse the browser while it
    /// is on. In the user's own browser this asks them first.
    #[serde(default)]
    decrypt: Option<bool>,
    /// Keep response bodies.
    #[serde(default)]
    bodies: Option<bool>,
}

/// Bodies shown to the model are cut here; the full kept body stays available to `replay_request`.
const BODY_SHOWN: usize = 8_000;

/// One line per request (`#id METHOD status url [resource] size time (rule)`), shared with the `pw` CLI.
pub fn exchange_line(e: &pw_protocol::net::ExchangeSummary) -> String {
    use pw_protocol::net::ExchangeState as S;
    let status = match (e.state, e.status) {
        (S::Held, _) => "HELD".to_string(),
        (S::Failed, _) => "FAILED".to_string(),
        (_, Some(s)) => s.to_string(),
        (S::Pending, None) => "…".to_string(),
        (S::Done, None) => "done".to_string(),
    };
    let mut line = format!("#{} {} {status} {}", e.id, e.method, e.url);
    if let Some(r) = &e.resource {
        line.push_str(&format!(" [{r}]"));
    }
    if let Some(s) = e.size {
        line.push_str(&format!(" {s} B"));
    }
    if let Some(d) = e.duration_ms {
        line.push_str(&format!(" {d} ms"));
    }
    if let Some(r) = &e.rule {
        line.push_str(&format!(" ({r})"));
    }
    if !e.decrypted {
        line.push_str(" (encrypted: `watch` the page to read what it requests)");
    }
    line
}

fn body_text(b: &Option<pw_protocol::net::Body>) -> String {
    match b {
        None => String::new(),
        Some(b) => match (&b.text, &b.base64) {
            (Some(t), _) => {
                let shown: String = t.chars().take(BODY_SHOWN).collect();
                let cut = shown.len() < t.len() || b.truncated;
                format!(
                    "{shown}{}",
                    if cut {
                        format!("\n… ({} bytes in all)", b.size)
                    } else {
                        String::new()
                    }
                )
            }
            (None, Some(_)) => format!("({} bytes of binary data)", b.size),
            (None, None) => String::new(),
        },
    }
}

/// One request in full, as text.
pub fn exchange_text(e: &pw_protocol::net::Exchange) -> String {
    let mut out = exchange_line(&e.summary);
    if let Some(err) = &e.error {
        out.push_str(&format!("\nerror: {err}"));
    }
    out.push_str("\n\nrequest headers:");
    for h in &e.request_headers {
        out.push_str(&format!("\n  {}: {}", h.name, h.value));
    }
    let req = body_text(&e.request_body);
    if !req.is_empty() {
        out.push_str(&format!("\n\nrequest body:\n{req}"));
    }
    if !e.response_headers.is_empty() {
        out.push_str("\n\nresponse headers:");
        for h in &e.response_headers {
            out.push_str(&format!("\n  {}: {}", h.name, h.value));
        }
    }
    let resp = body_text(&e.response_body);
    if !resp.is_empty() {
        out.push_str(&format!("\n\nresponse body:\n{resp}"));
    }
    if let Some(ws) = &e.ws {
        out.push_str(&format!(
            "\n\nwebsocket: {} frames sent, {} received{}",
            ws.sent_frames,
            ws.received_frames,
            if ws.open { " (open)" } else { "" }
        ));
    }
    out
}

fn mock(
    status: Option<u16>,
    headers: Vec<pw_protocol::net::Header>,
    body: Option<String>,
) -> pw_protocol::net::Mock {
    pw_protocol::net::Mock {
        status: status.unwrap_or(200),
        headers,
        body,
        body_base64: None,
    }
}

#[derive(Deserialize, JsonSchema)]
struct AccessArgs {
    /// How long (default 10, max 60).
    #[serde(default)]
    minutes: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct HistoryArgs {
    page: String,
    /// `back`, `forward` or `reload`.
    action: String,
}

#[derive(Deserialize, JsonSchema)]
struct UploadArgs {
    page: String,
    /// The file input (or the button that opens the file chooser).
    #[serde(flatten)]
    target: TargetArgs,
    /// Absolute paths of the files to upload.
    files: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CopyImageArgs {
    page: String,
    /// The image (its ref from `view`, or a selector)…
    #[serde(flatten)]
    target: TargetArgs,
    /// …or the image's address (e.g. a `src` from `extract` with kinds ["images"]).
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PasteArgs {
    page: String,
    /// Where to paste (a message box, an editor, a file input); default the focused element.
    #[serde(flatten)]
    target: TargetArgs,
    /// Paste through the Mac clipboard (a real paste every site takes), only if the user allowed it; use it when
    /// a site ignored a normal paste.
    #[serde(default)]
    native: bool,
}

#[derive(Deserialize, JsonSchema)]
struct TypeArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    text: String,
    /// Replace what the field holds.
    #[serde(default)]
    clear: bool,
    /// Press Enter afterwards.
    #[serde(default)]
    submit: bool,
    /// Where Enter sends: press it anyway, after you checked what goes out.
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize, JsonSchema)]
struct DialogArgs {
    page: String,
    /// OK (true) or Cancel (false).
    accept: bool,
    /// Answer text for a prompt.
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PressArgs {
    page: String,
    /// `Enter`, `Tab`, `Escape`, `ArrowDown`, `Shift+Tab`, …
    key: String,
    /// Where Enter sends: press it anyway, after you checked what goes out.
    #[serde(default)]
    confirm: bool,
    /// `read` (the page's content) or `view` (its elements) after it, in this answer; with words (`read Version`)
    /// only the parts with them. Default: what changed.
    #[serde(default)]
    then: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct HoverArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    /// `read` or `view` after it, in this answer; with words only the parts with them. Default: what changed (the
    /// controls the pointer brought up).
    #[serde(default)]
    then: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SelectArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    /// Visible option text.
    label: String,
    /// As click's: `read` or `view` after it, in this answer; with words (`read Total`) only the parts with them.
    #[serde(default)]
    then: Option<String>,
}

/// A field (ref or selector) and one of `text`, `option`, `checked`.
#[derive(Deserialize, JsonSchema)]
struct FieldArgs {
    #[serde(flatten)]
    target: TargetArgs,
    /// Text field: the text.
    #[serde(default)]
    text: Option<String>,
    /// Dropdown: the option's visible text.
    #[serde(default)]
    option: Option<String>,
    /// Checkbox, radio or switch.
    #[serde(default)]
    checked: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct FillFormArgs {
    page: String,
    /// In the order to fill them.
    fields: Vec<FieldArgs>,
}

#[derive(Deserialize, JsonSchema)]
struct CheckArgs {
    page: String,
    #[serde(flatten)]
    target: TargetArgs,
    /// Desired state (default true).
    #[serde(default = "yes")]
    checked: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
struct ScrollArgs {
    page: String,
    /// Pixels to scroll down (negative = up), 6000 at most in one call (the answer says how far it went). Ignored
    /// when a ref / selector is given.
    #[serde(default)]
    dy: f64,
    /// Keep scrolling down until no more comes (a list that loads as you scroll), in one call.
    #[serde(default)]
    to_end: bool,
    #[serde(flatten)]
    target: TargetArgs,
    /// `read` or `view` after it, in this answer; with words (`read love`) only the parts with them.
    #[serde(default)]
    then: Option<String>,
}

/// `scroll {to_end}`: scrolls at most this many times, for at most this long.
const SCROLL_TO_END_TIMES: usize = 60;
const SCROLL_TO_END_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// A tool's output: text, or an image.
enum Out {
    Text(String),
    Image { data: String, mime: String },
}

impl From<String> for Out {
    fn from(s: String) -> Self {
        Out::Text(s)
    }
}

impl Out {
    fn ok(v: impl Into<Out>) -> Result<Out, RpcError> {
        Ok(v.into())
    }
}

impl From<&str> for Out {
    fn from(s: &str) -> Self {
        Out::Text(s.to_owned())
    }
}

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
    run: fn(&mut Client, Value) -> Result<Out, RpcError>,
}

fn schema_of<T: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    let mut schema = serde_json::to_value(settings.into_generator().into_root_schema_for::<T>())
        .expect("schema");
    if let Some(o) = schema.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
        // The tool's own description says what it is for; a flattened struct's doc (`TargetArgs`) would repeat
        // itself here in every tool that has it.
        o.remove("description");
    }
    prune(&mut schema);
    schema
}

/// Drops what the generator adds that tells a model nothing, and that every request carries again: defaults that
/// mean "absent" (`null`, `false`, empty), an optional field's `null` type (leaving it out says the same; 42 of
/// them, 420 bytes), the integer width (`format: uint32`) and the `minimum: 0` that comes with it. Arguments are
/// checked when they are parsed, and still take `null` there. Walks schema keywords only, so a field that is named
/// like one (`read`'s `format`) stays.
fn prune(schema: &mut Value) {
    let Some(o) = schema.as_object_mut() else {
        return;
    };
    if let Some(Value::Array(types)) = o.get_mut("type") {
        types.retain(|t| t != "null");
        if types.len() == 1 {
            let only = types[0].clone();
            o.insert("type".into(), only);
        }
    }
    let null = json!({ "type": "null" });
    if let Some(Value::Array(any)) = o.get("anyOf")
        && any.len() == 2
        && any.contains(&null)
        && let Some(Value::Object(other)) = any.iter().find(|s| **s != null).cloned()
    {
        o.remove("anyOf");
        for (k, v) in other {
            o.entry(k).or_insert(v);
        }
    }
    if o.get("default").is_some_and(|d| {
        d.is_null()
            || *d == Value::Bool(false)
            || d.as_str() == Some("")
            || d.as_array().is_some_and(|a| a.is_empty())
            || d.as_object().is_some_and(|m| m.is_empty())
    }) {
        o.remove("default");
    }
    const NUMBER_FORMATS: [&str; 10] = [
        "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "double",
    ];
    if let Some(f) = o.get("format").and_then(Value::as_str)
        && (NUMBER_FORMATS.contains(&f) || f == "float")
    {
        if f.starts_with("uint") && o.get("minimum").and_then(Value::as_u64) == Some(0) {
            o.remove("minimum");
        }
        o.remove("format");
    }
    for (key, value) in o.iter_mut() {
        match key.as_str() {
            "properties" | "$defs" | "definitions" | "patternProperties" => {
                if let Some(m) = value.as_object_mut() {
                    m.values_mut().for_each(prune);
                }
            }
            "items" | "additionalProperties" | "not" | "contains" => prune(value),
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                if let Some(a) = value.as_array_mut() {
                    a.iter_mut().for_each(prune);
                }
            }
            _ => {}
        }
    }
}

fn args<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| invalid(&format!("bad arguments: {e}")))
}

fn page(id: String) -> PageId {
    PageId(id)
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "open_page",
        description: "Open a tab of yours (in the background) at a URL or search text; answers when the page is \
            ready, with its elements (or content: then=read). A tab of yours already at that URL comes back \
            instead. Open several in one turn: they load in parallel.",
        schema: schema_of::<OpenArgs>,
        run: |c, a| {
            let a: OpenArgs = args(a)?;
            check_then(a.then.as_deref())?;
            // A link's path from `view` or `read` (`/job/100`): as an address it would be searched for.
            if a.url.starts_with('/') && !a.url.starts_with("//") {
                return Err(invalid(&format!(
                    "`{}` is a path, not an address: put its site in front (https://site{}), or navigate your \
                     page on that site to it",
                    a.url, a.url
                )));
            }
            if a.find.is_some()
                && a.then
                    .as_deref()
                    .is_some_and(|t| t != "read" && t != "view")
            {
                return Err(invalid(
                    "`find` goes with then=read or then=view (or no `then`)",
                ));
            }
            let mut info = c.call::<m::PageOpen>(&m::PageOpenParams {
                session: None,
                url: Some(a.url),
                reuse: !a.new,
                sleep_after: a.sleep_after,
                light: false,
            })?;
            // One that sleeps wakes before it is described: the look that woke it came after a line that called it
            // asleep.
            if info.reused && info.asleep && a.then.as_deref() != Some("none") {
                c.call::<m::PageAwake>(&m::PageRef {
                    page: info.page.clone(),
                })?;
                let pages = c.call::<m::PageList>(&m::PageListParams::default())?.pages;
                if let Some(now) = pages.into_iter().find(|p| p.page == info.page) {
                    info = m::PageInfo {
                        reused: true,
                        ..now
                    };
                }
            }
            let head = if info.reused {
                format!("already open: {}", page_line(&info))
            } else {
                page_line(&info)
            };
            hint(Hint::Opened(info.url.clone()));
            Out::ok(with_page(
                c,
                head,
                &info.page.0,
                a.then.as_deref(),
                a.find.as_deref(),
            )?)
        },
    },
    Tool {
        name: "list_pages",
        description: "List your open tabs.",
        schema: schema_of::<Empty>,
        run: |c, _| {
            let list = c.call::<m::PageList>(&m::PageListParams::default())?;
            Out::ok(if list.pages.is_empty() {
                "no pages".into()
            } else {
                list.pages
                    .iter()
                    .map(page_line)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        },
    },
    Tool {
        name: "close_page",
        description: "Close one of your tabs.",
        schema: schema_of::<PageArgs>,
        run: |c, a| {
            let a: PageArgs = args(a)?;
            c.call::<m::PageClose>(&m::PageRef { page: page(a.page) })?;
            Out::ok("closed")
        },
    },
    Tool {
        name: "sleep_after",
        description: "How long one of your tabs may sit without a call from you before it sleeps (default 600 s; \
            secs null: never). A sleeping tab frees its memory; your next call on it wakes it, but the page loads \
            again: scroll, typed input and media position are lost (the answer says `woke`). Use null for a tab \
            whose state you must keep (a half-filled form, a running chat) while you work elsewhere.",
        schema: schema_of::<SleepAfterArgs>,
        run: |c, a| {
            let a: SleepAfterArgs = args(a)?;
            c.call::<m::PageSleepAfter>(&m::PageSleepAfterParams {
                page: page(a.page),
                secs: a.secs,
            })?;
            Out::ok(match a.secs {
                Some(s) => format!("sleeps after {s} s without a call"),
                None => "never sleeps on a timer".into(),
            })
        },
    },
    Tool {
        name: "wake_page",
        description: "Wake one of your sleeping tabs now (any call on it does that too). Its page loads again \
            from its history: scroll, typed input and media position are lost.",
        schema: schema_of::<PageArgs>,
        run: |c, a| {
            let a: PageArgs = args(a)?;
            let r = c.call::<m::PageAwake>(&m::PageRef { page: page(a.page) })?;
            // Said below already.
            c.woke.clear();
            Out::ok(if r.woke {
                "woke (it was asleep: its page loaded again, its state was lost)"
            } else {
                "awake (it wasn't asleep)"
            })
        },
    },
    Tool {
        name: "navigate",
        description: "Load a URL (or a path on the tab's site), or search text, in one of your tabs; answers \
            when the page is ready, with its elements (or content: then=read).",
        schema: schema_of::<NavigateArgs>,
        run: |c, a| {
            let a: NavigateArgs = args(a)?;
            let page_id = a.page.clone();
            // A path (`/job/100`, as `view` and `read` give a link on the page's own site): on the page's site.
            let url = if a.url.starts_with('/') && !a.url.starts_with("//") {
                let list = c.call::<m::PageList>(&m::PageListParams::default())?;
                let here = list
                    .pages
                    .iter()
                    .find(|p| p.page.0 == a.page)
                    .map(|p| p.url.clone())
                    .unwrap_or_default();
                match here
                    .find("://")
                    .and_then(|i| here[i + 3..].find('/').map(|j| i + 3 + j))
                {
                    Some(end) => format!("{}{}", &here[..end], a.url),
                    None if here.contains("://") => format!("{here}{}", a.url),
                    None => a.url,
                }
            } else {
                a.url
            };
            let r = c.call::<m::PageNavigate>(&m::PageNavigateParams {
                page: page(a.page),
                url,
                meta: CallMeta::default(),
            })?;
            let head = nav_line(&r);
            hint(Hint::Opened(r.url.clone()));
            Out::ok(with_page(c, head, &page_id, a.then.as_deref(), None)?)
        },
    },
    Tool {
        name: "notes",
        description: "Your private notes about sites (only you see them): remember what tripped you up, as \
            structured fields. A `pacing` note makes the browser slow down matching actions by itself \
            (rule.min_interval_ms) or wait for an element first (rule.wait_for).",
        schema: schema_of::<NotesArgs>,
        run: |c, a| {
            let a: NotesArgs = args(a)?;
            match a.action.as_str() {
                "list" => {
                    let r = c.call::<m::NotesList>(&m::NotesListParams {
                        page: a.page.map(page),
                    })?;
                    Out::ok(if r.notes.is_empty() {
                        "no notes".to_string()
                    } else {
                        r.notes.iter().map(note_line).collect::<Vec<_>>().join("\n")
                    })
                }
                "add" => {
                    let note = a.note.ok_or_else(|| invalid("`add` needs `note`"))?;
                    let n = c.call::<m::NotesAdd>(&m::NoteSpecParams {
                        note,
                        page: a.page.map(page),
                    })?;
                    Out::ok(format!("added {}", note_line(&n)))
                }
                "delete" => {
                    let id = a.id.ok_or_else(|| invalid("`delete` needs `id`"))?;
                    c.call::<m::NotesDelete>(&m::NoteIdParams { id })?;
                    Out::ok("deleted")
                }
                other => Err(invalid(&format!("unknown action `{other}`"))),
            }
        },
    },
    Tool {
        name: "request_tab",
        description: "Ask the user for a copy of the tab they are looking at, including its sign-ins (for sites \
            you can't log into yourself). Waits up to 2 minutes for their answer; they may decline.",
        schema: schema_of::<Empty>,
        run: |c, _| {
            let info = c.call::<m::PageForkRequest>(&m::ForkRequestParams::default())?;
            Out::ok(format!("shared with you: {}", page_line(&info)))
        },
    },
    Tool {
        name: "ask_user_to_fill",
        description: "Passwords, one-time codes, other secrets: the user types the field's value in the browser \
            themselves; you never see it. Waits up to 5 minutes.",
        schema: schema_of::<SecretArgs>,
        run: |c, a| {
            let a: SecretArgs = args(a)?;
            let r = c.call::<m::ActFillSecret>(&m::ActFillSecretParams {
                page: page(a.page),
                target: a.target.target()?,
                timeout_ms: None,
                meta: CallMeta::default(),
            })?;
            Out::ok(action_line("the user filled", &r))
        },
    },
    Tool {
        name: "ask_user_help",
        description: "Ask the user to do what only they can in a tab of yours: a security check (CAPTCHA), a \
            sign-in, a choice. They see your reason wherever they are, take your tab over, do it and give it back; \
            then this returns and you go on. Waits up to 5 minutes; if it says they haven't finished, call it again \
            to keep waiting. Never solve a security check yourself.",
        schema: schema_of::<HelpArgs>,
        run: |c, a| {
            let a: HelpArgs = args(a)?;
            c.call::<m::PageAskHelp>(&m::AskHelpParams {
                page: page(a.page),
                reason: a.reason,
                timeout_ms: None,
            })?;
            Out::ok("the user did it and gave the tab back".to_string())
        },
    },
    Tool {
        name: "sign_in_field",
        description: "Type a saved sign-in (`field`: username or password) into a field; you never see the \
            password. Only on that site's pages. Your own sign-ins need no approval; shared ones and the user's need \
            the user's approval the first time per site. `credentials` lists them.",
        schema: schema_of::<CredentialFillArgs>,
        run: |c, a| {
            let a: CredentialFillArgs = args(a)?;
            let r = c.call::<m::ActFillCredential>(&m::ActFillCredentialParams {
                page: page(a.page),
                target: a.target.target()?,
                field: a.field,
                site: a.site,
                username: a.username,
                timeout_ms: None,
                meta: CallMeta::default(),
            })?;
            Out::ok(action_line("filled the saved sign-in into", &r))
        },
    },
    Tool {
        name: "save_sign_in",
        description: "Save a sign-in you made (an account you created, a password you set) in your own vault: \
            only you see it, and `sign_in_field` types it later without you seeing it again. Never the user's \
            passwords: they save theirs.",
        schema: schema_of::<SaveSignInArgs>,
        run: |c, a| {
            let a: SaveSignInArgs = args(a)?;
            c.call::<m::CredentialAdd>(&m::CredentialAddParams {
                site: a.site.clone(),
                username: a.username.clone(),
                password: a.password,
                shared: false,
            })?;
            Out::ok(format!("saved {} on {} in your vault", a.username, a.site))
        },
    },
    Tool {
        name: "block_resources",
        description: "Make your tabs lighter and faster: stop them loading `image`, `font`, `media` and/or \
            `tracker` (known analytics and ad hosts). Applies to all your tabs, open or new; an empty list loads \
            everything again. Pages you need to see as a person would (layout, images) need them loaded.",
        schema: schema_of::<BlockArgs>,
        run: |c, a| {
            let a: BlockArgs = args(a)?;
            let r = c.call::<m::ResourcesBlock>(&m::ResourcesBlockParams {
                kinds: Some(a.kinds),
            })?;
            Out::ok(if r.kinds.is_empty() {
                "your tabs load everything".to_string()
            } else {
                format!("your tabs don't load: {}", r.kinds.join(", "))
            })
        },
    },
    Tool {
        name: "credentials",
        description: "Saved sign-ins you can use (sites and usernames, never passwords): your own, the agents' \
            shared ones, and the user's when they share them; and whether each needs the user's approval first.",
        schema: schema_of::<Empty>,
        run: |c, _| {
            let r = c.call::<m::CredentialList>(&m::Empty {})?;
            Out::ok(if r.credentials.is_empty() {
                "no saved sign-ins".to_string()
            } else {
                r.credentials
                    .iter()
                    .map(|e| {
                        format!(
                            "{} as {} ({}{})",
                            e.site,
                            e.username,
                            match e.vault {
                                m::CredentialVault::Own => "yours",
                                m::CredentialVault::Agents => "shared",
                                m::CredentialVault::User => "the user's",
                            },
                            if e.granted {
                                ""
                            } else {
                                "; the user approves the first use"
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        },
    },
    Tool {
        name: "extract",
        description: "Structured data from the page as JSON: tables (headers + rows), lists, forms (fields with \
            labels, values and refs, submit buttons), JSON-LD and page metadata; with kinds [\"images\"], the \
            images shown (address, alt, size, link). Cheaper and more exact than reading text when you need data \
            or want to fill a form.",
        schema: schema_of::<ExtractArgs>,
        run: |c, a| {
            let a: ExtractArgs = args(a)?;
            let target = match (a.node, a.selector) {
                (None, None) => None,
                (node, selector) => Some(TargetArgs { node, selector }.target()?),
            };
            let r = c.call::<m::TreeExtract>(&m::TreeExtractParams {
                page: page(a.page),
                kinds: a.kinds,
                target,
                max_items: a.max_items,
            })?;
            Out::ok(serde_json::to_string(&r).unwrap_or_default())
        },
    },
    Tool {
        name: "drag",
        description: "Drag an element onto another (drag and drop, sortable lists, sliders).",
        schema: schema_of::<DragArgs>,
        run: |c, a| {
            let a: DragArgs = args(a)?;
            let from = TargetArgs {
                node: a.from_ref,
                selector: a.from_selector,
            }
            .target()?;
            let to = TargetArgs {
                node: a.to_ref,
                selector: a.to_selector,
            }
            .target()?;
            let r = c.call::<m::ActDrag>(&m::ActDragParams {
                page: page(a.page.clone()),
                target: from,
                to,
                meta: CallMeta::default(),
            })?;
            // Where it went (`in [ref]`), so the move needn't be checked with a view.
            let line = action_line("dragged", &r);
            let navigated = new_document(c, &a.page, &r);
            Out::ok(after_action(c, line, &a.page, None, navigated)?)
        },
    },
    Tool {
        name: "wait_for",
        description: "Wait until text (or a CSS selector's element) appears, or with gone=true disappears: after \
            an action whose result takes a while (search results, \"Order confirmed\"). `then` shows the page \
            right after (view or read).",
        schema: schema_of::<WaitArgs>,
        run: |c, a| {
            let a: WaitArgs = args(a)?;
            check_then(a.then.as_deref())?;
            let timeout_ms = a.timeout_s.map(|s| (s * 1000.0) as u64);
            let page_id = a.page.clone();
            let r = match (a.text, a.selector) {
                (Some(text), _) => c.call::<m::WaitText>(&m::WaitTextParams {
                    page: page(a.page),
                    text,
                    gone: a.gone,
                    timeout_ms,
                })?,
                (None, Some(selector)) => c.call::<m::WaitSelector>(&m::WaitSelectorParams {
                    page: page(a.page),
                    selector,
                    gone: a.gone,
                    timeout_ms,
                })?,
                (None, None) => {
                    return Err(invalid(
                        "give `text` (words the page will show) or `selector`; a page being opened or loaded is \
                         already waited for by open_page / navigate",
                    ));
                }
            };
            let mut text = format!("done after {} ms (state {})", r.waited_ms, r.state);
            if let Some(hook) = &r.ready_hook {
                text.push_str(&format!(
                    ". It came after the page counted as ready: save it as a ready hook with notes (add: {}) and \
                     later loads of these pages wait for it themselves",
                    serde_json::to_string(hook).unwrap_or_default()
                ));
            }
            // What appeared, without another call.
            if let Some(t) = a.then.as_deref().filter(|t| *t != "none") {
                let (t, find) = split_then(t);
                if let Some(shown) = shown(c, &page_id, t, find)? {
                    text.push_str(&format!("\n\n{shown}"));
                }
            }
            Out::ok(text)
        },
    },
    Tool {
        name: "run_script",
        description: "Run a JavaScript program that drives your pages step by step without a round trip per step: \
            loops, form filling, scraping many pages. It runs sandboxed (no files or network of its own) and returns \
            what it passes to result(), with its log() lines; on an error you get the line and the page's elements. \
            `browser.open` opens a new tab; with `reuse: true` it gives back your tab already on that URL.",
        schema: schema_of::<ScriptArgs>,
        run: |c, a| {
            let a: ScriptArgs = args(a)?;
            let r = c.call::<m::ScriptRun>(&m::ScriptRunParams {
                source: a.source,
                args: a.args.unwrap_or_default(),
                timeout_ms: a.timeout_s.map(|s| (s * 1000.0) as u64),
                max_navigations: a.max_navigations,
                ..Default::default()
            })?;
            Out::ok(script_words(&r))
        },
    },
    Tool {
        name: "network",
        description: "The requests your pages made (URL, status, size, time), newest last; with `id`, one request \
            in full with headers and bodies. Use it to find the API behind a page, read JSON a page loaded, or see \
            why something failed. HTTPS shows sealed, as one line per site. To read it, `watch` the page: what it \
            requests from then on (after a click, while you type) is read from inside the browser, and an action's \
            result lists what it sent. `capture` reloads the page once to read its load too, and leaves it watched. \
            Both need `contents` on in network_settings; nothing is decrypted, and sites see the browser as they \
            always do. A watch ends 5 minutes after you last look at the page's requests; at most 3 pages are \
            watched at once. Cookies, tokens and other credentials show as placeholders such as \
            ⟦pw:cookie:example.com:sid⟧; you never see their values.",
        schema: schema_of::<NetworkArgs>,
        run: |c, a| {
            let a: NetworkArgs = args(a)?;
            let mut head = String::new();
            if let Some(on) = a.watch {
                let page_id = a
                    .page
                    .clone()
                    .ok_or_else(|| invalid("`watch` needs `page`"))?;
                let r = c.call::<m::NetWatch>(&m::NetWatchParams {
                    page: page(page_id.clone()),
                    on: Some(on),
                })?;
                head = match (on, r.watching, r.note) {
                    (_, true, _) => format!(
                        "watching {page_id}: its requests from now on are read from inside the browser\n"
                    ),
                    (true, false, Some(note)) => format!("not watching {page_id}: {note}\n"),
                    _ => format!("stopped watching {page_id}\n"),
                };
            }
            if a.capture {
                let page_id = a
                    .page
                    .clone()
                    .ok_or_else(|| invalid("`capture` needs `page`"))?;
                let r = c.call::<m::NetCapture>(&m::NetCaptureParams {
                    page: page(page_id),
                })?;
                head = format!(
                    "captured {} requests{}\n",
                    r.exchanges,
                    if r.watching {
                        " (read from inside the browser; the page stays watched)"
                    } else if r.tunnelled {
                        " (read from inside the browser)"
                    } else {
                        ""
                    }
                );
            }
            if let Some(id) = a.id {
                let e = c.call::<m::NetGet>(&m::NetGetParams {
                    id,
                    bodies: Some(true),
                })?;
                return Out::ok(exchange_text(&e));
            }
            let r = c.call::<m::NetList>(&m::NetListParams {
                since: a.since.unwrap_or(0),
                page: a.page.clone().map(page),
                url: a.url.clone(),
                state: a.state,
                limit: Some(200),
            })?;
            let watching = if r.watching.is_empty() {
                String::new()
            } else {
                let pages: Vec<&str> = r.watching.iter().map(|p| p.0.as_str()).collect();
                format!("\n(watching {})", pages.join(", "))
            };
            if r.exchanges.is_empty() {
                // A page nobody watches: what it asked for over HTTPS isn't known, which "no requests" alone hides.
                let unseen = a
                    .page
                    .as_ref()
                    .is_some_and(|id| !r.watching.iter().any(|w| w.0 == *id));
                let sealed = if unseen {
                    " that can be read: what this page sends over HTTPS is sealed until it is watched. `capture` \
                     reloads it and reads its load, `watch` reads what it sends from now on"
                } else {
                    ""
                };
                return Out::ok(format!("{head}no requests{sealed}{watching}"));
            }
            let mut out: Vec<String> = r.exchanges.iter().map(exchange_line).collect();
            out.push(format!("(next: since={}){watching}", r.next));
            Out::ok(format!("{head}{}", out.join("\n")))
        },
    },
    Tool {
        name: "intercept",
        description: "Rules for your pages' requests: hold them for your decision, drop them, answer them with a \
            mock, or change them on the way out. Also lists (`list`) and removes (`remove`) your rules.",
        schema: schema_of::<InterceptArgs>,
        run: |c, a| {
            use pw_protocol::net::{Modification, Rule, RuleAction};
            let a: InterceptArgs = args(a)?;
            let action = match a.action {
                InterceptDo::List => {
                    let r = c.call::<m::NetRules>(&m::Empty {})?;
                    return Out::ok(serde_json::to_string(&r.rules).unwrap_or_default());
                }
                InterceptDo::Remove => {
                    let id = a.id.ok_or_else(|| invalid("give the rule `id`"))?;
                    c.call::<m::NetUnintercept>(&m::NetIdParams { id })?;
                    return Out::ok(format!("rule {id} removed"));
                }
                InterceptDo::Hold => RuleAction::Hold,
                InterceptDo::Drop => RuleAction::Drop,
                InterceptDo::Mock => {
                    RuleAction::Fulfill(mock(a.mock_status, a.headers, a.mock_body))
                }
                InterceptDo::Modify => RuleAction::Modify(Modification {
                    method: None,
                    url: None,
                    set_headers: a.headers,
                    remove_headers: a.remove_headers,
                    body: a.body,
                }),
            };
            let r = c.call::<m::NetIntercept>(&Rule {
                url: a.url,
                method: a.method,
                action,
            })?;
            Out::ok(format!("rule {} added", r.id))
        },
    },
    Tool {
        name: "resolve_request",
        description: "Decide what happens to a held request (see `network` with state=held): send it on, \
            optionally changed; drop it; or answer it yourself. Unanswered, it goes on unchanged after a minute.",
        schema: schema_of::<ResolveArgs>,
        run: |c, a| {
            use pw_protocol::net::{Decision, Modification};
            let a: ResolveArgs = args(a)?;
            let decision = match a.decision {
                ResolveDo::Continue => Decision::Continue(Modification {
                    method: a.method,
                    url: a.url,
                    set_headers: a.headers,
                    remove_headers: a.remove_headers,
                    body: a.body,
                }),
                ResolveDo::Drop => Decision::Drop,
                ResolveDo::Mock => Decision::Fulfill(mock(a.mock_status, a.headers, a.body)),
            };
            let mut params = m::NetResolveParams {
                id: a.id,
                decision,
                confirm: None,
            };
            match held_by_host(a.confirm, |key| {
                params.confirm = key;
                c.call::<m::NetResolve>(&params)
            })? {
                Ok(_) => Out::ok(format!("request {} resolved", a.id)),
                Err(preview) => Out::ok(format!(
                    "not sent on yet: changed, this request isn't a read, and what it changes can't be taken back.\n\
                     {preview}\nIf that matches the task, resolve it again with confirm: true."
                )),
            }
        },
    },
    Tool {
        name: "replay_request",
        description: "Send a captured request again (with the page's cookies as captured), optionally changed, and \
            show the response. Handy for calling the API behind a page directly. To send a credential, put its \
            placeholder (from `network`) in the same header, cookie or query parameter, to the same site: the \
            browser fills in the value. A placeholder anywhere else is refused.",
        schema: schema_of::<ReplayArgs>,
        run: |c, a| {
            let a: ReplayArgs = args(a)?;
            let changed = a.method.is_some()
                || a.url.is_some()
                || !a.headers.is_empty()
                || !a.remove_headers.is_empty()
                || a.body.is_some();
            let mut params = m::NetReplayParams {
                request_id: None,
                id: a.id,
                modify: changed.then_some(pw_protocol::net::Modification {
                    method: a.method,
                    url: a.url,
                    set_headers: a.headers,
                    remove_headers: a.remove_headers,
                    body: a.body,
                }),
                timeout_ms: None,
                confirm: None,
            };
            match held_by_host(a.confirm, |key| {
                params.confirm = key;
                c.call::<m::NetReplay>(&params)
            })? {
                Ok(e) => Out::ok(exchange_text(&e)),
                Err(preview) => Out::ok(format!(
                    "not sent yet: this request isn't a read, and what it changes can't be taken back.\n{preview}\n\
                     If that matches the task, send it again with confirm: true."
                )),
            }
        },
    },
    Tool {
        name: "workflows",
        description: "Your saved workflows: shortcuts for tasks you worked out before. Before doing a task step by \
            step, list the ones for the page's URL; if one fits, use run_workflow instead. With `name`, one in \
            full; with `delete`, remove it.",
        schema: schema_of::<WorkflowsArgs>,
        run: |c, a| {
            let a: WorkflowsArgs = args(a)?;
            match a.name {
                Some(name) if a.delete => {
                    c.call::<m::WorkflowDelete>(&m::WorkflowNameParams { name: name.clone() })?;
                    Out::ok(format!("deleted workflow {name}"))
                }
                Some(name) => {
                    let w = c.call::<m::WorkflowGet>(&m::WorkflowNameParams { name })?;
                    Out::ok(serde_json::to_string(&w).unwrap_or_default())
                }
                None => {
                    let l = c.call::<m::WorkflowList>(&m::WorkflowListParams { url: a.url })?;
                    Out::ok(serde_json::to_string(&l.workflows).unwrap_or_default())
                }
            }
        },
    },
    Tool {
        name: "save_workflow",
        description: "Save what you just worked out as a workflow, so next time it runs without searching: the \
            steps (open, wait, find by role / name / link URL, act, read (with url: another page, in a tab of its own, \
            e.g. a mailbox), data = the page's own JSON request \
            via the network list, pick = the first item whose field contains a text, match = a regular \
            expression's match in a text such as a code in an email, extract = the page's JSON-LD, meta, tables, \
            lists or forms into a variable, transform = JavaScript kept in the step (the body of a function of \
            `inputs`, returning JSON; no page, network or browser in it) to merge, convert and clean data, \
            run = another of your workflows (its result into a variable), input = ask the caller, result), with \
            `{param}` / `{var.field}` templates. After a click that submits, add a wait for what the next page \
            shows, so a refused form stops the run there; the reply lists what isn't checked. Mark clicks that \
            post, buy or send as `side_effect`. Credentials only as the placeholders `network` showed. Saving \
            the same name again makes a new version.",
        schema: schema_of::<pw_protocol::workflow::WorkflowSpec>,
        run: |c, a| {
            let spec: pw_protocol::workflow::WorkflowSpec = args(a)?;
            let info = c.call::<m::WorkflowSave>(&spec)?;
            Out::ok(serde_json::to_string(&info).unwrap_or_default())
        },
    },
    Tool {
        name: "learn_workflow",
        description: "After doing a task on a page, get a draft workflow for it: the clicks, typing, choices and \
            checks you did on that page, as steps (pass the values you typed as inputs: they become parameters); \
            then, if the page's content came from its own JSON request, a `data` step that fetches it directly \
            (fast), otherwise a `read` step. Notes say what to check and what it can't know (steps on other \
            tabs, waits after submits). Finish it, then save_workflow.",
        schema: schema_of::<LearnWorkflowArgs>,
        run: |c, a| {
            let a: LearnWorkflowArgs = args(a)?;
            let r = c.call::<m::WorkflowLearn>(&m::WorkflowLearnParams {
                name: a.name,
                page: page(a.page),
                inputs: a.inputs,
                examples: a.examples,
                base: a.base,
            })?;
            Out::ok(serde_json::to_string(&r).unwrap_or_default())
        },
    },
    Tool {
        name: "run_workflow",
        description: "Run a saved workflow. It ends `done` (with its result), `needs_input` (answer its question \
            and pass its `state` back as `resume`; a step with a side effect needs `allow_side_effects`), or \
            `diverged` (the site changed: do that step by hand, then save the workflow again), or `unknown_outcome` \
            (a step that posts or buys started but wasn't seen to finish: check the site; if it happened, resume \
            with it_happened: true, else do it by hand).",
        schema: schema_of::<RunWorkflowArgs>,
        run: |c, a| {
            let a: RunWorkflowArgs = args(a)?;
            let mut r = c.call::<m::WorkflowRun>(&m::WorkflowRunParams {
                name: a.name,
                params: a.params,
                resume: a.resume,
                answer: a.answer,
                allow_side_effects: a.allow_side_effects,
                it_happened: a.it_happened,
                timeout_ms: None,
            })?;
            if (a.fields.is_some() || a.limit.is_some())
                && let pw_protocol::workflow::RunOutcome::Done { result, .. } = &mut r
            {
                *result = select_fields(result.take(), a.fields.as_deref(), a.limit);
            }
            Out::ok(serde_json::to_string(&r).unwrap_or_default())
        },
    },
    Tool {
        name: "spawn_workflow",
        description: "Many pages of one kind (a list's items): after doing 2 by hand, hand the rest to a background \
            run. It reads each in a tab of its own, outside your context, and gives back only each one's result. \
            `spec`: {params: [\"url\"], steps: [{kind: open, url: \"{url}\"}, {kind: read, into: \"t\", markdown: \
            true}, {kind: match, from: \"t\", pattern: \"regex with one group\", into: \"x\"}, {kind: result, value: \
            \"{x}\"}]}. read with markdown: true gives the Markdown the read tool shows you, plain text without; also \
            {kind: wait, text}. End with only the values you need, not a page's text. Reading only: nothing that \
            clicks or posts. Optional spec.expect: JavaScript checks of each result, e.g. expect(/\\d/.test(res.result), \
            \"skip\").",
        schema: schema_of::<SpawnWorkflowArgs>,
        run: |c, a| {
            let a: SpawnWorkflowArgs = args(a)?;
            let (items, from) = match (a.items_from.is_empty(), a.items.is_empty()) {
                (true, _) => (a.items, None),
                (false, true) => {
                    let (items, note) = items_from_page(c, &a.items_from, &a.done)?;
                    (items, Some(note))
                }
                (false, false) => return Err(invalid("pass `items` or `items_from`, not both")),
            };
            let spec = match a.spec {
                Some(mut spec) => {
                    // A draft isn't saved: its name and scope are only labels. A name that isn't one is made one, and
                    // a missing scope is the items' site, so a call isn't sent back for either.
                    let first = a
                        .done
                        .iter()
                        .map(|d| &d.params)
                        .chain(items.iter())
                        .flat_map(|p| p.values())
                        .find_map(|v| v.as_str().filter(|u| u.contains("://")));
                    draft_labels(&mut spec, first);
                    Some(args::<pw_protocol::workflow::WorkflowSpec>(Value::Object(
                        spec,
                    ))?)
                }
                None => None,
            };
            let r = c.call::<m::WorkflowSpawn>(&pw_protocol::workflow::SpawnParams {
                spec,
                name: a.name,
                items,
                done: a.done,
                tabs: None,
                interval_ms: None,
            })?;
            let from = from.map(|n| format!(" ({n})")).unwrap_or_default();
            if a.wait {
                // One call for a short list: the run's end and its results.
                let s = c.call::<m::WorkflowStatus>(&m::WorkflowStatusParams {
                    run: r.run.clone(),
                    cursor: None,
                    wait_ms: Some(60_000),
                })?;
                use pw_protocol::workflow::BatchState as S;
                if matches!(s.state, S::Running | S::Queued) {
                    watch(&r.run);
                }
                let mut out = fit_results(&s);
                if !from.is_empty() {
                    out["items_from"] =
                        Value::String(from.trim().trim_matches(['(', ')']).to_string());
                }
                return Out::ok(out.to_string());
            }
            watch(&r.run);
            Out::ok(format!(
                "background run {}: {} items{from}. background_run with wait gives the end in one call",
                r.run, r.items
            ))
        },
    },
    Tool {
        name: "background_run",
        description: "A background run's state and results. `diverged`: an item didn't match (its reason, its tab \
            kept): do that one by hand, then action: resume finishes the rest.",
        schema: schema_of::<BackgroundRunArgs>,
        run: |c, a| {
            let a: BackgroundRunArgs = args(a)?;
            let r = m::WorkflowRunRef { run: a.run.clone() };
            let s = match a.action {
                Some(RunAction::Cancel) => c.call::<m::WorkflowCancel>(&r)?,
                Some(RunAction::Resume) => {
                    let s = c.call::<m::WorkflowResume>(&r)?;
                    watch(&a.run);
                    s
                }
                None => c.call::<m::WorkflowStatus>(&m::WorkflowStatusParams {
                    run: a.run.clone(),
                    cursor: a.cursor,
                    wait_ms: a.wait.then_some(60_000),
                })?,
            };
            use pw_protocol::workflow::BatchState as S;
            if !matches!(s.state, S::Running | S::Queued) {
                // The agent sees it stopped: no line about it later.
                unwatch(&a.run);
            }
            let out = fit_results(&s);
            Out::ok(out.to_string())
        },
    },
    Tool {
        name: "send_request",
        description: "Send a new request through the browser's session and show the response, e.g. the API a page \
            uses with other parameters. Cookies aren't added on their own: put the placeholders `network` showed \
            for them in the same header, cookie or query parameter, to the same site, and the browser fills in the \
            values. A placeholder anywhere else is refused.",
        schema: schema_of::<SendArgs>,
        run: |c, a| {
            let a: SendArgs = args(a)?;
            let mut params = m::NetSendParams {
                request_id: None,
                method: a.method,
                url: a.url,
                headers: a.headers,
                body: a.body,
                timeout_ms: None,
                confirm: None,
            };
            match held_by_host(a.confirm, |key| {
                params.confirm = key;
                c.call::<m::NetSend>(&params)
            })? {
                Ok(e) => Out::ok(exchange_text(&e)),
                Err(preview) => Out::ok(format!(
                    "not sent yet: this request isn't a read, and what it changes can't be taken back.\n{preview}\n\
                     If that matches the task, send it again with confirm: true."
                )),
            }
        },
    },
    Tool {
        name: "save_file",
        description: "Download a file (an image, a PDF, any URL) with your page's session into your own folder \
            (~/.purowser/agents/<you>/assets) and get its local path, e.g. to attach it with upload. At most 25 \
            MB. To put an image into a message or post, copy_image and paste are simpler.",
        schema: schema_of::<SaveFileArgs>,
        run: |c, a| {
            let a: SaveFileArgs = args(a)?;
            let r = c.call::<m::NetSave>(&m::NetSaveParams {
                page: page(a.page),
                url: a.url,
                name: a.name,
                timeout_ms: None,
                request_id: None,
            })?;
            Out::ok(format!(
                "saved {} ({} bytes, {})",
                r.path,
                r.bytes,
                if r.mime.is_empty() {
                    "unknown type"
                } else {
                    &r.mime
                }
            ))
        },
    },
    Tool {
        name: "copy_image",
        description: "Copy an image to your own clipboard (not the user's): an image on the page, or one at a URL. \
            Then paste puts it into a message, a post or an editor on any site, like Copy Image and Paste would.",
        schema: schema_of::<CopyImageArgs>,
        run: |c, a| {
            let a: CopyImageArgs = args(a)?;
            let target = match (a.target.node, &a.target.selector) {
                (None, None) => None,
                _ => Some(a.target.target()?),
            };
            let r = c.call::<m::ActCopyImage>(&m::ActCopyImageParams {
                page: page(a.page),
                target,
                url: a.url,
                meta: CallMeta::default(),
            })?;
            // What a paste then gives: the send preview names it (and warns of a thumbnail). Said here too: a caller
            // whose sends are confirmed by someone else (the browser's assistant) never sees that preview.
            *LAST_COPY.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.src.clone());
            let small = looks_like_thumbnail(&r.src) || r.bytes < 12_000;
            Out::ok(format!(
                "copied {} ({} bytes, {}){}; kept at {}",
                r.src,
                r.bytes,
                r.mime,
                if small { THUMBNAIL_NOTE } else { "" },
                r.path
            ))
        },
    },
    Tool {
        name: "paste",
        description: "Paste the image you copied (copy_image) into an element: a message box, an editor, a file \
            input. Check with view or screenshot that the site shows it before sending.",
        schema: schema_of::<PasteArgs>,
        run: |c, a| {
            let a: PasteArgs = args(a)?;
            let page_of_paste = a.page.clone();
            let target = match (a.target.node, &a.target.selector) {
                (None, None) => None,
                _ => Some(a.target.target()?),
            };
            let r = c.call::<m::ActPaste>(&m::ActPasteParams {
                page: page(a.page),
                target,
                clipboard: a.native.then_some(m::ClipboardKind::System),
                meta: CallMeta::default(),
            })?;
            let copied = LAST_COPY.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let line = attach_line(
                "pasted",
                &r,
                &page_of_paste,
                copied.map(|c| format!("the image copied from {c}")),
            );
            let navigated = new_document(c, &page_of_paste, &r);
            Out::ok(after_action(c, line, &page_of_paste, None, navigated)?)
        },
    },
    Tool {
        name: "read_pages",
        description: "Read several pages at once, for research: each URL is opened, read as Markdown and closed, \
            in parallel, in one call. Use it instead of opening pages one by one when you only need their \
            content. For a fact or two from each of many pages, give `find` (the words next to each): only \
            those parts come back.",
        schema: schema_of::<ReadPagesArgs>,
        run: |c, a| {
            let a: ReadPagesArgs = args(a)?;
            if a.urls.is_empty() || a.urls.len() > READ_PAGES_MAX {
                return Err(invalid(&format!("give 1 to {READ_PAGES_MAX} URLs")));
            }
            let max = a.max_bytes.unwrap_or(6000);
            let find = a.find.map(OneOrMany::words).unwrap_or_default();
            let find = &find;
            // At most READ_PAGES_AT_ONCE tabs at a time: a tab is a web process's worth of memory.
            let next = std::sync::atomic::AtomicUsize::new(0);
            let mut texts: Vec<Option<Result<String, RpcError>>> =
                (0..a.urls.len()).map(|_| None).collect();
            let done = std::sync::Mutex::new(&mut texts);
            std::thread::scope(|scope| {
                for _ in 0..READ_PAGES_AT_ONCE.min(a.urls.len()) {
                    let mut c = c.sibling();
                    let (next, done, urls) = (&next, &done, &a.urls);
                    scope.spawn(move || {
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(url) = urls.get(i) else { break };
                            let text = read_one(&mut c, url, max, find);
                            if let Ok(mut d) = done.lock() {
                                d[i] = Some(text);
                            }
                        }
                    });
                }
            });
            if find.is_empty() {
                shared_lines_once(&mut texts);
            }
            let parts: Vec<String> = texts
                .into_iter()
                .zip(&a.urls)
                .map(|(t, url)| match t {
                    Some(Ok(text)) => format!("## {url}\n\n{text}"),
                    Some(Err(e)) => format!("## {url}\n\n(failed: {})", e.message),
                    None => format!("## {url}\n\n(failed)"),
                })
                .collect();
            Out::ok(parts.join("\n\n---\n\n"))
        },
    },
    Tool {
        name: "site_files",
        description: "What a site publishes for machines, checked in one call: /llms.txt and /llms-full.txt (docs \
            written for models: read these before crawling docs), /sitemap.xml and the sitemaps robots.txt names \
            (every page's URL), and feeds. Says which exist, their size and how they start.",
        schema: schema_of::<SiteFilesArgs>,
        run: |c, a| {
            let a: SiteFilesArgs = args(a)?;
            let origin = origin_of(&a.url).ok_or_else(|| invalid("not an http(s) URL"))?;
            let found: Vec<Option<String>> = std::thread::scope(|scope| {
                let jobs: Vec<_> = SITE_FILES
                    .iter()
                    .map(|(path, kind)| {
                        let mut c = c.sibling();
                        let url = format!("{origin}{path}");
                        scope.spawn(move || site_file(&mut c, &url, kind))
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
            });
            let found: Vec<String> = found.into_iter().flatten().collect();
            Out::ok(if found.is_empty() {
                format!(
                    "{origin} publishes none of: {}",
                    SITE_FILES
                        .iter()
                        .map(|f| f.0)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                found.join("\n\n")
            })
        },
    },
    Tool {
        name: "network_settings",
        description: "Show or change what the browser records of network traffic: `contents` (read your tabs' \
            requests and responses, HTTPS included; in the user's own browser this asks them), `bodies` (keep \
            response bodies), and `decrypt` (only to hold or change HTTPS requests; some sites refuse the browser \
            while it is on).",
        schema: schema_of::<NetworkSettingsArgs>,
        run: |c, a| {
            let a: NetworkSettingsArgs = args(a)?;
            let r = c.call::<m::NetConfig>(&m::NetConfigParams {
                decrypt: a.decrypt,
                contents: a.contents,
                bodies: a.bodies,
                timeout_ms: None,
            })?;
            Out::ok(format!(
                "contents: {}, decrypt: {}, bodies: {} (up to {} bytes each), held requests go on after {} s",
                r.contents,
                r.decrypt,
                r.bodies,
                r.body_limit,
                r.hold_timeout_ms / 1000
            ))
        },
    },
    Tool {
        name: "request_access",
        description: "Ask the user to let you work in the tab they are looking at (their own page and sign-ins) for \
            a few minutes. You can act there only while they look at another tab, and you can't close it.",
        schema: schema_of::<AccessArgs>,
        run: |c, a| {
            let a: AccessArgs = args(a)?;
            let info = c.call::<m::PageAccessRequest>(&m::AccessRequestParams {
                minutes: a.minutes,
                timeout_ms: None,
            })?;
            Out::ok(format!("access granted: {}", page_line(&info)))
        },
    },
    Tool {
        name: "history",
        description: "Go back, forward, or reload one of your tabs, and wait until it loaded.",
        schema: schema_of::<HistoryArgs>,
        run: |c, a| {
            let a: HistoryArgs = args(a)?;
            let p = m::PageRef { page: page(a.page) };
            let r = match a.action.as_str() {
                "back" => c.call::<m::PageBack>(&p)?,
                "forward" => c.call::<m::PageForward>(&p)?,
                "reload" => c.call::<m::PageReload>(&p)?,
                other => return Err(invalid(&format!("unknown action `{other}`"))),
            };
            Out::ok(nav_line(&r))
        },
    },
    Tool {
        name: "upload",
        description: "Upload local files through a file input, or the button that opens the file chooser (view marks \
            it `upload here`; hidden file inputs are handled). The answer says whether the page shows them.",
        schema: schema_of::<UploadArgs>,
        run: |c, a| {
            let a: UploadArgs = args(a)?;
            let page_id = a.page.clone();
            let names: Vec<String> = a
                .files
                .iter()
                .map(|f| f.rsplit('/').next().unwrap_or(f).to_string())
                .collect();
            let r = c.call::<m::ActUpload>(&m::ActUploadParams {
                page: page(a.page),
                target: a.target.target()?,
                files: a.files,
                meta: CallMeta::default(),
            })?;
            let line = attach_line(
                "uploaded",
                &r,
                &page_id,
                Some(format!("the files {}", names.join(", "))),
            );
            let navigated = new_document(c, &page_id, &r);
            Out::ok(after_action(c, line, &page_id, None, navigated)?)
        },
    },
    Tool {
        name: "dialog",
        description: "Answer the alert / confirm / prompt dialog a page is showing (actions report it). The page \
            is frozen until you do.",
        schema: schema_of::<DialogArgs>,
        run: |c, a| {
            let a: DialogArgs = args(a)?;
            c.call::<m::PageDialog>(&m::DialogParams {
                page: page(a.page),
                accept: a.accept,
                text: a.text,
            })?;
            Out::ok("answered")
        },
    },
    Tool {
        name: "screenshot",
        description: "A picture of the page's viewport. Prefer view / read; this is for layout, images, charts, or \
            when text isn't enough. With `name` or `full` it goes into a file in your own folder \
            (~/.purowser/agents/<you>/assets), and you get its path.",
        schema: schema_of::<ScreenshotArgs>,
        run: |c, a| {
            let a: ScreenshotArgs = args(a)?;
            let png = a
                .name
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".png"));
            let save = a.full || a.name.is_some();
            let shot = c.call::<m::PageScreenshot>(&m::ScreenshotParams {
                page: page(a.page),
                format: match png {
                    true => m::ImageFormat::Png,
                    false => m::ImageFormat::Jpeg,
                },
                max_width: Some(1280),
                full: a.full,
                save,
                name: a.name,
            })?;
            match save {
                true => Out::ok(picture_words(&shot, a.full)),
                false => Ok(Out::Image {
                    data: shot.data,
                    mime: shot.media_type,
                }),
            }
        },
    },
    Tool {
        name: "view",
        description: "The page's interactive elements, one per line: [ref] role \"name\" and state; act on the refs. \
            Grouped by place (above the screen, on it, below it). `obscured`: covered (a banner, a dialog), not \
            clickable until that is dismissed. An item without a name is named by the lines `in` it.",
        schema: schema_of::<ViewArgs>,
        run: |c, a| {
            let a: ViewArgs = args(a)?;
            let since = if a.changes && a.find.is_none() {
                c.last_view(&a.page)
            } else {
                None
            };
            let tree = c.call::<m::TreeView>(&m::TreeViewParams {
                now: look_now(),
                keys: false,
                page: page(a.page.clone()),
                budget_bytes: a.budget_bytes,
                since,
                peek: false,
                find: a.find.clone(),
            })?;
            let Some(words) = &a.find else {
                c.set_last_view(&a.page, tree.state.clone());
                return Out::ok(render_tree(&tree));
            };
            // A part of the page: not the base of the next `changes`.
            Out::ok(if tree.nodes.is_empty() {
                none_with(words, &tree)
            } else {
                format!("elements with “{words}”:\n{}", render_tree(&tree))
            })
        },
    },
    Tool {
        name: "read",
        description: "The page's content as Markdown (main content: headings, lists, tables, links), or with \
            format=text all visible text.",
        schema: schema_of::<ReadArgs>,
        run: |c, a| {
            let a: ReadArgs = args(a)?;
            let r = c.call::<m::TreeRead>(&m::TreeReadParams {
                peek: false,
                now: look_now(),
                page: page(a.page),
                format: match a.format.as_deref() {
                    Some("text") => m::ReadFormat::Text,
                    Some("markdown") | None => m::ReadFormat::Markdown,
                    Some(other) => return Err(invalid(&format!("unknown format `{other}`"))),
                },
                // 0: all of it, as with `view`.
                max_bytes: match a.max_bytes {
                    Some(0) => None,
                    // With `find`, a short answer: the parts with the words, not every one of them.
                    n => Some(n.unwrap_or(if a.find.is_some() {
                        FIND_BUDGET
                    } else {
                        20_000
                    })),
                },
                find: a.find.clone(),
            })?;
            Out::ok(render_read(&r, a.find.as_deref(), PART_BY_READ))
        },
    },
    Tool {
        name: "click",
        description: "Click an element (a real, trusted mouse click). A button that sends, posts, buys or deletes \
            first shows what would go out instead; check it, then click again with confirm: true.",
        schema: schema_of::<ClickArgs>,
        run: |c, a| {
            let a: ClickArgs = args(a)?;
            check_then(a.then.as_deref())?;
            if !a.confirm
                && let Some(n) = a.target.node
                && let Some(preview) = before_it_goes(c, &a.page, n)?
            {
                held(c, &a.page, &format!("click [{n}]"), &preview);
                return Out::ok(preview);
            }
            if a.confirm {
                confirmed(
                    c,
                    &a.page,
                    &format!("click [{}]", a.target.node.unwrap_or(0)),
                );
                // What was attached went with it: the next send's preview mustn't name it.
                forget_given(&a.page);
            }
            let page_id = a.page.clone();
            let mut params = m::ActTargetParams {
                page: page(a.page),
                target: a.target.target()?,
                confirm: None,
                meta: CallMeta::default(),
            };
            let double = a.double;
            let r = match held_by_host(a.confirm, |key| {
                params.confirm = key;
                if double {
                    c.call::<m::ActDblclick>(&params)
                } else {
                    c.call::<m::ActClick>(&params)
                }
            })? {
                Ok(r) => r,
                Err(preview) => {
                    return Out::ok(format!(
                        "not done yet: {preview}\nIf that matches the task, click again with confirm: true."
                    ));
                }
            };
            let line = action_line(
                if a.double {
                    "double-clicked"
                } else {
                    "clicked"
                },
                &r,
            );
            let navigated = new_document(c, &page_id, &r);
            Out::ok(after_action(
                c,
                line,
                &page_id,
                a.then.as_deref(),
                navigated,
            )?)
        },
    },
    Tool {
        name: "type",
        description: "Click into a field and type text with real key presses; `submit` presses Enter after (where \
            Enter sends, it first shows what would go out; then press Enter with confirm: true).",
        schema: schema_of::<TypeArgs>,
        run: |c, a| {
            let a: TypeArgs = args(a)?;
            let target = match (a.target.node, &a.target.selector) {
                (None, None) => None,
                _ => Some(a.target.target()?),
            };
            let p = page(a.page.clone());
            let mut r = c.call::<m::ActType>(&m::ActTypeParams {
                page: p.clone(),
                target: target.clone(),
                text: a.text,
                clear: a.clear,
                meta: CallMeta::default(),
            })?;
            if a.submit && a.confirm {
                confirmed(c, &a.page, "Enter");
                forget_given(&a.page);
            }
            if a.submit
                && !a.confirm
                && let Some(preview) = before_enter(c, &a.page, a.target.node)?
            {
                held(c, &a.page, "Enter", &preview);
                return Out::ok(format!(
                    "{}; Enter not pressed: {preview}\n(To send it: press Enter with confirm: true; the text is \
                     typed already.)",
                    action_line("typed", &r)
                ));
            }
            if a.submit {
                r = match held_by_host(a.confirm, |key| {
                    c.call::<m::ActPress>(&m::ActPressParams {
                        page: p.clone(),
                        key: "Enter".into(),
                        target: None,
                        confirm: key,
                        meta: CallMeta::default(),
                    })
                })? {
                    Ok(r) => r,
                    Err(preview) => {
                        return Out::ok(format!(
                            "{}; Enter not pressed: {preview}\nIf that matches the task, press Enter with \
                             confirm: true (the text is typed already).",
                            action_line("typed", &r)
                        ));
                    }
                };
            }
            let line = action_line("typed", &r);
            let navigated = new_document(c, &a.page, &r);
            let answer = after_action(c, line, &a.page, None, navigated)?;
            // Typed into a field of a form that sends: what it would send, so the click can be confirmed at once.
            let held = match target {
                // Best effort: the text is typed, and an error here would read as a failed type (typed again).
                Some(field) if !a.submit && !navigated => {
                    form_send(c, &a.page, field, false).ok().flatten()
                }
                _ => None,
            };
            Out::ok(match held {
                Some(h) => format!("{answer}\n{h}"),
                None => answer,
            })
        },
    },
    Tool {
        name: "hover",
        description: "Move the pointer onto an element and leave it there: what shows only then (a message's reactions \
            and menu, a menu's items) appears. Text that is no control gets a ref from `view` with `find`.",
        schema: schema_of::<HoverArgs>,
        run: |c, a| {
            let a: HoverArgs = args(a)?;
            check_then(a.then.as_deref())?;
            let r = c.call::<m::ActHover>(&m::ActTargetParams {
                page: page(a.page.clone()),
                target: a.target.target()?,
                confirm: None,
                meta: CallMeta::default(),
            })?;
            let line = action_line("hovered", &r);
            let navigated = new_document(c, &a.page, &r);
            Out::ok(after_action(
                c,
                line,
                &a.page,
                a.then.as_deref(),
                navigated,
            )?)
        },
    },
    Tool {
        name: "press",
        description: "Press a key or chord in the focused element.",
        schema: schema_of::<PressArgs>,
        run: |c, a| {
            let a: PressArgs = args(a)?;
            check_then(a.then.as_deref())?;
            if a.key.eq_ignore_ascii_case("enter")
                && !a.confirm
                && let Some(preview) = before_enter(c, &a.page, None)?
            {
                return Out::ok(preview);
            }
            let key = a.key.clone();
            let r = match held_by_host(a.confirm, |k| {
                c.call::<m::ActPress>(&m::ActPressParams {
                    page: page(a.page.clone()),
                    key: key.clone(),
                    target: None,
                    confirm: k,
                    meta: CallMeta::default(),
                })
            })? {
                Ok(r) => r,
                Err(preview) => {
                    return Out::ok(format!(
                        "not done yet: {preview}\nIf that matches the task, press it again with confirm: true."
                    ));
                }
            };
            let line = action_line("pressed", &r);
            let navigated = new_document(c, &a.page, &r);
            Out::ok(after_action(
                c,
                line,
                &a.page,
                a.then.as_deref(),
                navigated,
            )?)
        },
    },
    Tool {
        name: "select",
        description: "Pick an option of a dropdown (<select>) by its visible text.",
        schema: schema_of::<SelectArgs>,
        run: |c, a| {
            let a: SelectArgs = args(a)?;
            check_then(a.then.as_deref())?;
            let r = c.call::<m::ActSelect>(&m::ActSelectParams {
                page: page(a.page.clone()),
                target: a.target.target()?,
                value: None,
                label: Some(a.label),
                meta: CallMeta::default(),
            })?;
            // The list showed that option already: nothing was picked, and the page heard nothing (a person's
            // choice of the item a menu shows changes nothing either). Said with what a person would do next, or
            // the model waits for a page that isn't coming.
            if r.already {
                let at = r
                    .resolved
                    .map(|n| format!(" [{}]", n.0))
                    .unwrap_or_default();
                return Out::ok(format!(
                    "already selected{at}: the list shows that option, so nothing was picked and the page heard no \
                     change. If the page should act on it, select another option first, then this one."
                ));
            }
            // As any other action: what the pick made appear, or the page it led to (a year list that loads
            // another page). Its bare line left every pick to be followed by a look.
            let line = action_line("selected", &r);
            let navigated = new_document(c, &a.page, &r);
            Out::ok(after_action(
                c,
                line,
                &a.page,
                a.then.as_deref(),
                navigated,
            )?)
        },
    },
    Tool {
        name: "fill_form",
        description: "Fill a form's fields in one call: text fields (real key presses, replacing what they hold), \
            dropdowns (option text), checkboxes and radios; one settle at the end. If a button sends the form, the \
            answer shows what it would send: if that matches the task, click it with confirm: true.",
        schema: schema_of::<FillFormArgs>,
        run: |c, a| {
            let a: FillFormArgs = args(a)?;
            let mut fields = Vec::with_capacity(a.fields.len());
            for f in &a.fields {
                fields.push(m::FormField {
                    target: f.target.target()?,
                    text: f.text.clone(),
                    label: f.option.clone(),
                    value: None,
                    checked: f.checked,
                });
            }
            let n = fields.len();
            let r = c.call::<m::ActFillForm>(&m::ActFillFormParams {
                page: page(a.page.clone()),
                fields,
                meta: CallMeta::default(),
            })?;
            let line = action_line(&filled(n), &r);
            let navigated = new_document(c, &a.page, &r);
            let preview = match a.fields.first().map(|f| f.target.target()) {
                // Best effort: the form is filled, and an error here would read as a failed fill.
                Some(Ok(field)) if !navigated => form_send(c, &a.page, field, true).ok().flatten(),
                _ => None,
            };
            Out::ok(match preview {
                Some(p) => format!("{line}\n{p}"),
                None => after_action(c, line, &a.page, None, navigated)?,
            })
        },
    },
    Tool {
        name: "check",
        description: "Set a checkbox, radio button or switch to checked (or unchecked).",
        schema: schema_of::<CheckArgs>,
        run: |c, a| {
            let a: CheckArgs = args(a)?;
            let r = c.call::<m::ActCheck>(&m::ActCheckParams {
                page: page(a.page),
                target: a.target.target()?,
                checked: a.checked,
                meta: CallMeta::default(),
            })?;
            Out::ok(action_line(
                if a.checked { "checked" } else { "unchecked" },
                &r,
            ))
        },
    },
    Tool {
        name: "scroll",
        description: "Scroll an element into view, or the page by `dy` pixels; `to_end` scrolls until no more \
            comes.",
        schema: schema_of::<ScrollArgs>,
        run: |c, a| {
            let a: ScrollArgs = args(a)?;
            check_then(a.then.as_deref())?;
            let target = match (a.target.node, &a.target.selector) {
                (None, None) => None,
                _ => Some(a.target.target()?),
            };
            if a.to_end && target.is_some() {
                return Err(invalid("`to_end` scrolls the page: give no ref / selector"));
            }
            let line = if a.to_end {
                scroll_to_end(c, &a.page)?
            } else {
                let r = c.call::<m::ActScroll>(&m::ActScrollParams {
                    page: page(a.page.clone()),
                    target,
                    dx: 0.0,
                    dy: a.dy,
                    meta: CallMeta::default(),
                })?;
                let line = action_line("scrolled", &r);
                match &r.effects.scrolled {
                    Some(what) if !what.is_empty() => format!("{line}: {what}"),
                    _ => line,
                }
            };
            match a.then.as_deref() {
                None => Out::ok(line),
                then => Out::ok(after_action(c, line, &a.page, then, false)?),
            }
        },
    },
];

#[derive(Deserialize, JsonSchema)]
struct Empty {}

/// Every tool, on or off.
#[cfg(test)]
fn tools() -> Vec<Value> {
    TOOLS.iter().map(definition).collect()
}

fn definition(t: &Tool) -> Value {
    json!({ "name": t.name, "description": t.description, "inputSchema": (t.schema)() })
}

/// The tools a model is sent with every request, by group. `core` is what most tasks need; the others are listed
/// only once turned on (`more_tools`, or `purowser-mcp --tools`), so they don't cost every request. A tool that is
/// off still answers when called by name: groups save context, they don't guard anything.
/// Code mode (`purowser-mcp --tools code`), in place of `core`: pages are looked at with tools and acted on by a
/// script, many steps per call. Its tools belong to their own groups too; the rest come on with `more_tools`.
const CODE_TOOLS: &[&str] = &[
    "open_page",
    "view",
    "read",
    "list_pages",
    "close_page",
    "run_script",
];

pub const GROUPS: &[(&str, &str, &[&str])] = &[
    (
        "core",
        "pages, back / forward, elements, actions, forms, drag and drop, waiting, screenshots",
        &[
            "open_page",
            "navigate",
            "history",
            "view",
            "read",
            "click",
            "type",
            "select",
            "check",
            "fill_form",
            "drag",
            "press",
            "hover",
            "scroll",
            "wait_for",
            "screenshot",
            "list_pages",
            "close_page",
            // Listed from the start, not turned on in the middle of a task: a tool list that changes then makes
            // the model's provider bill the whole conversation again (measured: 9 of 13 runs missed the cache
            // right there, 6–11 thousand tokens; 0 of 7 with the list unchanged).
            "read_pages",
        ],
    ),
    (
        "research",
        "a site's llms.txt / sitemap, tables, lists, JSON-LD, images",
        &["site_files", "extract"],
    ),
    (
        "workflows",
        "saved shortcuts for tasks done before",
        &[
            "workflows",
            "run_workflow",
            "learn_workflow",
            "save_workflow",
        ],
    ),
    (
        "script",
        "a JavaScript program driving your pages, no round trip per step",
        &["run_script"],
    ),
    (
        "network",
        "a page's own data requests: list, send, replay, intercept, block",
        &[
            "network",
            "network_settings",
            "send_request",
            "replay_request",
            "intercept",
            "resolve_request",
            "block_resources",
        ],
    ),
    (
        "files",
        "upload a file, save files, copy an image, paste",
        &["upload", "save_file", "copy_image", "paste"],
    ),
    (
        "tabs",
        "the user's tabs (ask for one or for access), sleeping tabs",
        &["request_tab", "request_access", "wake_page", "sleep_after"],
    ),
    (
        "notes",
        "what you remember about a site (ready hooks, pacing)",
        &["notes"],
    ),
    (
        "credentials",
        "sign-ins and secrets (passwords, codes), the user's help (a security check)",
        &[
            "sign_in_field",
            "save_sign_in",
            "ask_user_to_fill",
            "ask_user_help",
            "credentials",
        ],
    ),
    ("dialogs", "a page's alert, confirm or prompt", &["dialog"]),
];

/// What `core` is for beside code mode's tools.
const CORE_BESIDE_CODE: &str = "a tool for each single step that run_script does many of: click, type, drag, wait; and \
                                screenshot, a picture you see";

const MORE_TOOLS: &str = "more_tools";

/// How the note on a group begins that came on with another tool's answer. (Clients wait for their list to change on it.)
const TURNED_ON: &str = "turned on for you: ";

/// How a tool is reached that came on in the middle of a task: some clients read the list once and never again, and their
/// model asked for the same group over and over, since the tools it was told of never came.
const NOT_LISTED: &str = "one that isn't in your list you call through more_tools: {\"call\": \"<tool>\", \
                          \"arguments\": {…}}";

/// Speculative workflows' tools (`pw_protocol::features`). Not a group a model turns on: listed with the core tools,
/// from the start, when the server was started with `--speculative-workflows`, and unknown otherwise.
const SPECULATIVE: &str = "speculative";
const SPECULATIVE_TOOLS: &[&str] = &["spawn_workflow", "background_run"];

/// The groups on, in the order they came on (`core` or `code` first): a group's tools join the end of the list, so the
/// part of the list a model's provider has cached stays the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGroups(Vec<&'static str>);

impl Default for ToolGroups {
    fn default() -> Self {
        Self(vec!["core"])
    }
}

impl ToolGroups {
    /// The script tools alone (`--tools code`): what `purowser-mcp` lists when it is told nothing. A task then takes
    /// the fewest requests, and the list is under half of `core`'s.
    pub fn code() -> Self {
        Self(vec!["code"])
    }

    /// `all`, or group names separated by commas (`core` is added).
    pub fn parse(spec: &str) -> Result<Self, String> {
        // `code` first: instead of `core`, not with it.
        let mut g = if spec.split(',').next().map(str::trim) == Some("code") {
            Self(vec!["code"])
        } else {
            Self::default()
        };
        for name in spec
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != "code")
        {
            if name == "all" {
                for (n, _, _) in GROUPS {
                    g.add(n);
                }
            } else {
                g.add(group(name).ok_or_else(|| unknown_group(name))?);
            }
        }
        Ok(g)
    }

    /// The tools listed with these groups on, by name.
    fn listed(&self) -> Vec<&'static str> {
        let mut listed: Vec<&str> = Vec::new();
        for g in &self.0 {
            let names = match *g {
                "code" => CODE_TOOLS,
                SPECULATIVE => SPECULATIVE_TOOLS,
                g => tools_of(g),
            };
            for t in TOOLS.iter().filter(|t| names.contains(&t.name)) {
                if !listed.contains(&t.name) {
                    listed.push(t.name);
                }
            }
        }
        listed
    }

    /// What turning on the group `name` would add. (Code mode lists the script group's one tool, and some of core's.)
    fn adds(&self, name: &str) -> Vec<&'static str> {
        let listed = self.listed();
        tools_of(name)
            .iter()
            .filter(|t| !listed.contains(t))
            .copied()
            .collect()
    }

    /// The tools of `name` that the list didn't begin with (its first group's).
    fn since_the_start(&self, name: &str) -> Vec<&'static str> {
        let first = Self(self.0.iter().take(1).copied().collect()).listed();
        tools_of(name)
            .iter()
            .filter(|t| !first.contains(t))
            .copied()
            .collect()
    }

    /// The groups that would add something: name, what it is for, the tools it would add.
    fn off(&self) -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
        GROUPS
            .iter()
            .map(|(name, what, _)| match *name {
                "core" if self.0.contains(&"code") => (*name, CORE_BESIDE_CODE, self.adds(name)),
                name => (name, *what, self.adds(name)),
            })
            .filter(|(_, _, adds)| !adds.is_empty())
            .collect()
    }

    /// With speculative workflows' tools, right after the first group (`core` or `code`): part of the list from the
    /// start.
    pub fn with_speculative(mut self) -> Self {
        if !self.0.contains(&SPECULATIVE) {
            self.0.insert(1.min(self.0.len()), SPECULATIVE);
        }
        self
    }

    /// Turns `name` on; `false` when it was on already.
    fn add(&mut self, name: &'static str) -> bool {
        if self.0.contains(&name) {
            return false;
        }
        self.0.push(name);
        true
    }
}

/// The tools of the group `name`.
fn tools_of(name: &str) -> &'static [&'static str] {
    GROUPS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map_or(&[], |(_, _, tools)| tools)
}

fn group(name: &str) -> Option<&'static str> {
    GROUPS.iter().map(|(n, _, _)| *n).find(|n| *n == name)
}

fn unknown_group(name: &str) -> String {
    let names: Vec<&str> = GROUPS.iter().map(|(n, _, _)| *n).collect();
    format!("no tool group `{name}`; there are {}", names.join(", "))
}

/// The tools of the groups that are on, and `more_tools` while some are off.
fn tools_in(groups: &ToolGroups) -> Vec<Value> {
    // Group by group in the order they came on, each in the tools' own order: a group turned on mid-task adds to the
    // end instead of shifting the tools after its place in the full list.
    let mut list = definitions(&groups.listed());
    if !groups.off().is_empty() {
        list.push(more_tools_definition(groups));
    }
    list
}

#[derive(Debug, Deserialize, JsonSchema)]
struct MoreToolsArgs {
    /// Groups to turn on.
    #[serde(default)]
    enable: Vec<String>,
    /// A tool to run now, by its name: any one, also one that isn't in your list.
    #[serde(default)]
    call: Option<String>,
    /// The arguments of the tool in `call`.
    #[serde(default)]
    arguments: Option<serde_json::Map<String, Value>>,
}

fn more_tools_definition(groups: &ToolGroups) -> Value {
    let off: Vec<String> = groups
        .off()
        .iter()
        .map(|(n, what, _)| format!("{n} ({what})"))
        .collect();
    json!({
        "name": MORE_TOOLS,
        "description": format!(
            "Turn on more tools when the task needs them (`enable` a group: they then appear in your list), or run \
             one of them at once (`call`, with its `arguments`), in your list or not. Off now: {}.",
            off.join("; ")
        ),
        "inputSchema": schema_of::<MoreToolsArgs>(),
    })
}

/// `more_tools`: turns groups on. Answers which came on, and each of their tools in a line; and what came on, a group with
/// its tools each (then the list changed).
fn more_tools(groups: &mut ToolGroups, arguments: &Value) -> (Value, Vec<String>) {
    let text = |t: String, error: bool| json!({ "content": [{ "type": "text", "text": t }], "isError": error });
    let a: MoreToolsArgs = match args(arguments.clone()) {
        Ok(a) => a,
        Err(e) => return (text(e.message, true), Vec::new()),
    };
    let (mut on, mut came, mut already, mut lines) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for name in &a.enable {
        let Some(g) = group(name) else {
            return (text(unknown_group(name), true), came);
        };
        let adds = groups.adds(g);
        let new = groups.add(g) && !adds.is_empty();
        if new {
            came.push(format!("{g}: {}", adds.join(", ")));
        }
        // Asked for again: the client's list may still be the one it began with.
        let tools = if new { adds } else { groups.since_the_start(g) };
        if !tools.is_empty() {
            if new { &mut on } else { &mut already }.push(g);
            lines.extend(
                TOOLS
                    .iter()
                    .filter(|t| tools.contains(&t.name))
                    .map(in_a_line),
            );
        }
    }
    if lines.is_empty() {
        let off: Vec<String> = groups
            .off()
            .iter()
            .map(|(n, what, tools)| format!("{n} ({what}): {}", tools.join(", ")))
            .collect();
        let t = if off.is_empty() {
            "every tool is on already".to_string()
        } else {
            format!("nothing new turned on. Off: {}", off.join("; "))
        };
        return (text(t, false), came);
    }
    // ("on now: " first: clients wait for their list to change on it.)
    let mut said = Vec::new();
    if !on.is_empty() {
        said.push(format!("on now: {}", on.join(", ")));
    }
    if !already.is_empty() {
        said.push(format!("on already: {}", already.join(", ")));
    }
    let t = format!(
        "{}. Their tools ({NOT_LISTED}; `?` may be left out, and a call that can't be run answers with all it takes):\n{}",
        said.join("; "),
        lines.join("\n")
    );
    (text(t, false), came)
}

/// A tool in one line, for a model whose list may not have it: its name, what it takes, its description's first sentence.
fn in_a_line(t: &Tool) -> String {
    let schema = (t.schema)();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut takes: Vec<String> = required.iter().map(|n| n.to_string()).collect();
    takes.extend(
        schema["properties"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.keys())
            .filter(|n| !required.contains(&n.as_str()))
            .map(|n| format!("{n}?")),
    );
    let sentence = t
        .description
        .split_once(". ")
        .map_or(t.description, |(s, _)| s);
    let mut says = String::new();
    for word in sentence.trim_end_matches('.').split(' ') {
        if says.len() + word.len() > 150 {
            says.push('…');
            break;
        }
        if !says.is_empty() {
            says.push(' ');
        }
        says.push_str(word);
    }
    format!("{} {{{}}}: {says}", t.name, takes.join(", "))
}

/// The call that `more_tools` was given to pass on (`call`, `arguments`), as a tool call's `name` and `arguments`.
fn to_pass_on(arguments: &Value) -> Option<Value> {
    let a: MoreToolsArgs = args(arguments.clone()).ok()?;
    Some(json!({ "name": a.call?, "arguments": a.arguments.unwrap_or_default() }))
}

/// A tool called through `more_tools`. The model may never have seen what it takes: a call that can't be run answers with
/// that, or with the names there are.
fn call_passed_on(client: &mut Client, params: &Value) -> Value {
    let (mut result, wrong) = tool_result(client, params);
    let name = params["name"].as_str().unwrap_or_default();
    if wrong && let Some(text) = result["content"][0]["text"].as_str() {
        let there = |t: &&Tool| !SPECULATIVE_TOOLS.contains(&t.name) || speculative(client);
        let more = match TOOLS.iter().filter(there).find(|t| t.name == name) {
            Some(t) => format!("{name} takes: {}", (t.schema)()),
            None => {
                let names: Vec<&str> = TOOLS.iter().filter(there).map(|t| t.name).collect();
                format!("there are: {}", names.join(", "))
            }
        };
        result["content"][0]["text"] = Value::String(format!("{text}\n{more}"));
    }
    result
}

/// The tools named, as a model is given them (name, description, input schema), in that order; unknown names are
/// left out.
pub fn definitions(names: &[&str]) -> Vec<Value> {
    names
        .iter()
        .filter_map(|n| TOOLS.iter().find(|t| t.name == *n))
        .map(definition)
        .collect()
}

/// One tool call, `{"name", "arguments"}`, as the MCP server makes it: the result as MCP gives it (`content`,
/// `isError`).
pub fn call_tool(client: &mut Client, params: &Value) -> Value {
    tool_result(client, params).0
}

/// `call_tool`, and whether the call itself was wrong (its arguments, or a tool that isn't there).
fn tool_result(client: &mut Client, params: &Value) -> (Value, bool) {
    let name = params["name"].as_str().unwrap_or_default();
    let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
    client.woke.clear();
    let mut outcome = match TOOLS.iter().find(|t| t.name == name) {
        // Speculative workflows' tools don't exist for a server started without them.
        Some(tool) if SPECULATIVE_TOOLS.contains(&tool.name) && !speculative(client) => {
            Err(invalid(&format!("unknown tool `{name}`")))
        }
        Some(tool) => (tool.run)(client, arguments.clone()),
        None => Err(invalid(&format!("unknown tool `{name}`"))),
    };
    // A page this call woke from sleep: the model must know its earlier state (input, scroll) is gone.
    let mut woke = std::mem::take(&mut client.woke);
    woke.dedup();
    if let (Ok(Out::Text(text)), false) = (&mut outcome, woke.is_empty()) {
        *text = format!(
            "(page {} was asleep and woke: it loaded again, its earlier state (scroll, typed input) is lost)\n{text}",
            woke.join(", ")
        );
    }
    if let Ok(Out::Text(text)) = &mut outcome
        && LOOKS.contains(&name)
    {
        text.push_str(&format!("\n(read {})", utc(std::time::SystemTime::now())));
    }
    let wrong = matches!(&outcome, Err(e) if e.data.detail.contains_key(AS_GIVEN));
    let result = match outcome {
        Ok(Out::Text(text)) => {
            json!({ "content": [{ "type": "text", "text": text }], "isError": false })
        }
        Ok(Out::Image { data, mime }) => {
            json!({ "content": [{ "type": "image", "data": data, "mimeType": mime }], "isError": false })
        }
        Err(e) => {
            // A page that isn't the agent's (the error names it), not other refusals (control off, a sign-in).
            if e.kind() == pw_protocol::ErrorKind::Forbidden && e.data.detail.get("page").is_some()
            {
                hint(Hint::Forbidden);
            }
            let mut text = error_words(&e);
            if e.kind() == pw_protocol::ErrorKind::RefNotFound
                && arguments.get("selector").is_some()
                && let Some(page_id) = arguments.get("page").and_then(Value::as_str)
            {
                text.push_str(&selector_miss(client, name, page_id));
            }
            if name == "run_script" {
                let source = arguments["source"].as_str().unwrap_or_default();
                text.push_str(&where_it_failed(client, &e, source));
            }
            json!({ "content": [{ "type": "text", "text": text }], "isError": true })
        }
    };
    (result, wrong)
}

/// Of a script that failed: the place in it, what it had done by then (that stays done), its log, and the page as it left
/// it, which is what the next try starts from.
fn where_it_failed(c: &mut Client, e: &RpcError, source: &str) -> String {
    let detail = &e.data.detail;
    let number = |key: &str| detail.get(key).and_then(Value::as_u64);
    let mut s = String::new();
    if e.message.starts_with("the script ran out of time") {
        s.push_str(
            " (`timeout_s`: 60 unless you give more, up to 600). What it had gathered is lost: do less in one \
             script, or keep each part as it comes (`browser.save`, `log`)",
        );
    }
    if let Some(line) = number("line") {
        s.push_str(&format!("\nat line {line}"));
        if let Some(code) = statement_at(source, line, number("column").unwrap_or(1)) {
            s.push_str(&format!(": {code}"));
        }
    }
    if let Some(n) = number("actions").filter(|n| *n > 0) {
        let many = if n == 1 { "" } else { "s" };
        s.push_str(&format!(
            "\ndone before that, and not undone: {n} action{many}"
        ));
    }
    let logs = detail.get("logs").and_then(Value::as_array);
    let logs: Vec<&str> = logs
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !logs.is_empty() {
        s.push_str(&format!("\nlog:\n{}", logs.join("\n")));
    }
    let tree = detail.get("tree").cloned();
    if let Some(page) = detail.get("page").and_then(Value::as_str)
        && let Some(t) = tree.and_then(|t| serde_json::from_value::<m::TreeViewResult>(t).ok())
    {
        c.set_last_view(page, t.state.clone());
        s.push_str(&format!("\n\npage {page} now:\n{}", render_tree(&t)));
    }
    s
}

/// The statement of `source` that is at a line and a column (both from 1), cut to a line of a log.
fn statement_at(source: &str, line: u64, column: u64) -> Option<String> {
    const MOST: usize = 120;
    let line: Vec<char> = source
        .lines()
        .nth(line.checked_sub(1)? as usize)?
        .chars()
        .collect();
    let at = (column.saturating_sub(1) as usize).min(line.len());
    let from = line[..at]
        .iter()
        .rposition(|c| *c == ';')
        .map_or(0, |i| i + 1);
    let to = line[at..]
        .iter()
        .position(|c| *c == ';')
        .map_or(line.len(), |i| at + i);
    let code: String = line[from..to].iter().collect();
    let code = code.trim();
    if code.is_empty() {
        return None;
    }
    Some(match code.char_indices().nth(MOST) {
        Some((cut, _)) => format!("{}…", &code[..cut]),
        None => code.to_string(),
    })
}

/// The tools that give what a page shows: their answers say when it was read. A page changes, and what an agent reports of
/// one is as of a time that nothing else tells it.
const LOOKS: &[&str] = &[
    "open_page",
    "navigate",
    "history",
    "view",
    "read",
    "read_pages",
    "run_script",
    "screenshot",
];

/// `2026-03-03 14:05:09 UTC`.
fn utc(at: std::time::SystemTime) -> String {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, s) = (secs / 86_400, secs % 86_400);
    // The day of a proleptic Gregorian calendar whose years begin in March (H. Hinnant's algorithm).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!(
        "{y}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// The words a tool answers with when a call of the protocol failed.
pub fn error_words(e: &RpcError) -> String {
    let kind = serde_json::to_value(e.kind()).unwrap_or_default();
    let kind = kind.as_str().unwrap_or("error");
    let mut text = format!("{kind}: {}", e.message);
    if let Some(reason) = e.data.detail.get("reason").and_then(Value::as_str)
        && !e.message.contains(reason)
    {
        text.push_str(&format!(" ({reason})"));
    }
    if let Some(over) = e.data.detail.get("over").and_then(Value::as_str) {
        text.push_str(&format!(" (over it: {over})"));
    }
    text
}

/// The words a tool answers with for a call of the protocol that went well, for the browser's own windows (they show the
/// user what an agent got): a look's, an action's line, where a page is. What a tool adds from a look of its own is that
/// look's words. `None` for a call no such words are of.
pub fn answer_words(method: &str, params: &Value, result: &Value) -> Option<String> {
    fn of<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
        serde_json::from_value(v.clone()).ok()
    }
    let find = params.get("find").and_then(Value::as_str);
    let verb = match method {
        "tree.view" => return Some(view_words(&of(result)?, find)),
        "tree.read" => return Some(read_words(&of(result)?, find)),
        "page.open" | "page.fork_request" | "page.access_request" => {
            return Some(page_line(&of(result)?));
        }
        "page.navigate" | "page.back" | "page.forward" | "page.reload" => {
            let r: m::NavResult = of(result)?;
            return Some(nav_line(&r));
        }
        "script.run" => return Some(script_words(&of(result)?)),
        "act.click" => "clicked",
        "act.dblclick" => "double-clicked",
        "act.type" | "act.fill" => "typed",
        "act.fill_form" => {
            let n = params.get("fields")?.as_array()?.len();
            return Some(action_line(&filled(n), &of(result)?));
        }
        "act.fill_secret" => "the user filled",
        "act.fill_credential" => "filled the saved sign-in into",
        "act.select" => "selected",
        "act.check" if params.get("checked") == Some(&Value::Bool(false)) => "unchecked",
        "act.check" => "checked",
        "act.press" => "pressed",
        "act.hover" => "hovered",
        "act.scroll" => "scrolled",
        "act.drag" => "dragged",
        "act.paste" => "pasted",
        "act.upload" => "uploaded",
        _ => return None,
    };
    Some(action_line(verb, &of(result)?))
}

/// A picture that was saved.
fn picture_words(shot: &m::ScreenshotResult, full: bool) -> String {
    let what = match (full, shot.cut) {
        (false, _) => "the viewport".to_string(),
        (true, None) => "the whole page".to_string(),
        (true, Some(m::Cut::Long)) => {
            "its upper part; the page goes on below: scroll there and take one of each screen"
                .into()
        }
        (true, Some(m::Cut::Inside)) => {
            "what is on the screen: a part of the page scrolls, not the page; scroll that part and \
             take one of each screen"
                .into()
        }
    };
    format!(
        "saved {} ({} × {} pixels, {} bytes): {what}",
        shot.path.as_deref().unwrap_or("nowhere"),
        shot.width,
        shot.height,
        shot.bytes.unwrap_or(0),
    )
}

fn filled(fields: usize) -> String {
    format!(
        "filled {fields} field{}",
        if fields == 1 { "" } else { "s" }
    )
}

// ── Rendering: compact text for model context ───────────────────────────────────────────────────────────────────

const READ_PAGES_MAX: usize = 20;
/// Pages of one site read together repeat its menus, sidebars and footers: from three pages on, a line that every
/// page has is shown on the first one only (pages of one kind then cost what tells them apart, bench).
fn shared_lines_once(texts: &mut [Option<Result<String, RpcError>>]) {
    use std::collections::HashSet;
    let worth = |l: &str| l.trim().len() >= 4;
    let pages: Vec<HashSet<&str>> = texts
        .iter()
        .filter_map(|t| t.as_ref()?.as_ref().ok())
        .map(|t| t.lines().filter(|l| worth(l)).collect())
        .collect();
    if pages.len() < 3 {
        return;
    }
    let shared: HashSet<String> = pages[0]
        .iter()
        .filter(|l| pages[1..].iter().all(|p| p.contains(*l)))
        .map(|l| l.to_string())
        .collect();
    if shared.is_empty() {
        return;
    }
    let mut first = true;
    for t in texts.iter_mut() {
        let Some(Ok(text)) = t else { continue };
        if first {
            first = false;
            continue;
        }
        let kept: Vec<&str> = text.lines().filter(|l| !shared.contains(*l)).collect();
        let left_out = text.lines().count() - kept.len();
        if left_out > 0 {
            *text = format!(
                "({left_out} lines the first page shows too are left out)\n{}",
                kept.join("\n")
            );
        }
    }
}

/// Pages `read_pages` has open at once.
const READ_PAGES_AT_ONCE: usize = 8;

/// Opens `url` in a tab of its own, reads it, closes it (a tab that was already open stays). The tab is light: it is
/// only read, so it loads no images, fonts or media.
fn read_one(c: &mut Client, url: &str, max: u64, find: &[String]) -> Result<String, RpcError> {
    let info = c.call::<m::PageOpen>(&m::PageOpenParams {
        session: None,
        url: Some(url.to_string()),
        reuse: true,
        sleep_after: None,
        light: true,
    })?;
    let mut read = |find: Option<String>| {
        c.call::<m::TreeRead>(&m::TreeReadParams {
            peek: false,
            now: look_now(),
            page: info.page.clone(),
            format: m::ReadFormat::Markdown,
            max_bytes: Some(max),
            find,
        })
        // The tab is closed by now: a part of the rest comes by opening it again.
        .map(|r| render_read(&r, None, PART_BY_OPEN))
    };
    // Whatever the reads give, a tab opened here is closed after them.
    let text = if find.is_empty() {
        read(None)
    } else {
        find.iter()
            .map(|words| read(Some(words.clone())))
            .collect::<Result<Vec<_>, _>>()
            .map(|parts| parts.join("\n"))
    };
    if !info.reused {
        let _ = c.call::<m::PageClose>(&m::PageRef {
            page: info.page.clone(),
        });
    }
    text
}

/// The files `site_files` looks for, and what each is.
const SITE_FILES: [(&str, &str); 7] = [
    ("/llms.txt", "llms"),
    ("/llms-full.txt", "llms"),
    ("/sitemap.xml", "sitemap"),
    ("/sitemap_index.xml", "sitemap"),
    ("/robots.txt", "robots"),
    ("/feed", "feed"),
    ("/rss.xml", "feed"),
];

/// `https://host[:port]` of a URL.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}"))
}

/// One machine file, if the site has it: a summary by kind. A page of HTML where a file should be (sites that
/// answer every path with their app) counts as absent.
fn site_file(c: &mut Client, url: &str, kind: &str) -> Option<String> {
    let e = c
        .call::<m::NetSend>(&m::NetSendParams {
            method: None,
            url: url.to_string(),
            headers: vec![],
            body: None,
            timeout_ms: Some(10_000),
            request_id: None,
            confirm: None,
        })
        .ok()?;
    if e.summary.status != Some(200) {
        return None;
    }
    let text = body_text(&e.response_body);
    let head = text.trim_start();
    if head.is_empty() || head.starts_with("<!") || head.to_ascii_lowercase().starts_with("<html") {
        return None;
    }
    let size = e
        .response_body
        .as_ref()
        .map_or(text.len() as u64, |b| b.size);
    let lines = |n: usize| head.lines().take(n).collect::<Vec<_>>().join("\n");
    Some(match kind {
        "llms" => format!("{url} ({size} bytes):\n{}", lines(12)),
        "sitemap" => {
            let locs: Vec<&str> = text
                .split("<loc>")
                .skip(1)
                .filter_map(|p| p.split("</loc>").next())
                .collect();
            format!(
                "{url} ({size} bytes, {} URLs):\n{}",
                locs.len(),
                locs.iter().take(10).copied().collect::<Vec<_>>().join("\n")
            )
        }
        "robots" => {
            let maps: Vec<&str> = text
                .lines()
                .filter(|l| l.to_ascii_lowercase().starts_with("sitemap:"))
                .collect();
            if maps.is_empty() {
                return None;
            }
            format!("{url} names sitemaps:\n{}", maps.join("\n"))
        }
        _ => format!("{url} ({size} bytes): a feed"),
    })
}

/// The image this agent last copied (`copy_image`), and what it pasted on each page: shown before a send.
static LAST_COPY: Mutex<Option<String>> = Mutex::new(None);
/// Per page: what the agent gave it last (the image it pasted, the files it uploaded), for the send preview.
static PASTED: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> =
    std::sync::LazyLock::new(Default::default);
/// Per page: the images the page showed after the agent's last paste or upload (its own preview of them).
static ATTACHED: std::sync::LazyLock<Mutex<std::collections::HashMap<String, Vec<String>>>> =
    std::sync::LazyLock::new(Default::default);

use pw_protocol::sends::goes_out;

/// An action the host may hold as a send (`needs_confirmation`): done, or held with what would go out. With
/// `confirm` (the model checked this step's preview) the host's key goes with it at once.
fn held_by_host<R>(
    confirm: bool,
    mut call: impl FnMut(Option<String>) -> Result<R, RpcError>,
) -> Result<Result<R, String>, RpcError> {
    match call(None) {
        Err(e) if e.kind() == pw_protocol::error::ErrorKind::NeedsConfirmation => {
            let field = |k: &str| {
                e.data
                    .detail
                    .get(k)
                    .and_then(|v| v.as_str())
                    .map(String::from)
            };
            match (confirm, field("confirm")) {
                (true, Some(key)) => call(Some(key)).map(Ok),
                _ => Ok(Err(field("preview").unwrap_or_default())),
            }
        }
        r => r.map(Ok),
    }
}

/// What a likely thumbnail looks like: a search engine's preview, or a small resized copy.
fn looks_like_thumbnail(src: &str) -> bool {
    src.contains("encrypted-tbn")
        || src.contains("gstatic.com/images")
        || src.contains("/thumb/")
        || {
            let px = src
                .split('/')
                .filter_map(|p| p.split_once("px-"))
                .find_map(|(n, _)| n.parse::<u32>().ok());
            px.is_some_and(|n| n < 800)
        }
}

/// What an action made appear on the page (a Send button after pasting, a menu after a click), from the tree's
/// delta against the agent's last look, so it needn't look again: the first `APPEARED_MAX` of them, or the whole view
/// when so much changed that it is another view. Empty when nothing new showed.
fn appeared(c: &mut Client, page_id: &str) -> String {
    let Some(since) = c.last_view(page_id) else {
        return String::new();
    };
    // Practically the whole tree: a new element anywhere counts, not only within a small budget (what was there
    // already outside the last look's budget is told apart: `outside_base`). Still a budget, so on a huge page the
    // view keeps to the elements near the screen instead of naming thousands (and timing out).
    let Ok(tree) = c.call::<m::TreeView>(&m::TreeViewParams {
        now: look_now(),
        keys: false,
        page: page(page_id.to_string()),
        budget_bytes: Some(APPEARED_BUDGET),
        since: Some(since),
        peek: true,
        find: None,
    }) else {
        return String::new();
    };
    let Some(delta) = &tree.delta else {
        return String::new();
    };
    let changed = changed_of(delta);
    // So much changed that it is another view (a route within the page, a list replaced): the view itself, the
    // look that would otherwise come next.
    if changed.len() > APPEARED_VIEW {
        let n = changed.len();
        return match shown(c, page_id, "view", None) {
            Ok(Some(v)) => {
                format!("\nthe page changed a lot ({n} elements new or changed); it is now:\n{v}")
            }
            Err(e) => format!(
                "\nthe page changed a lot ({n} elements new or changed): look with view ({})",
                e.message
            ),
            Ok(None) => {
                format!("\nthe page changed a lot ({n} elements new or changed): look with view")
            }
        };
    }
    note_needs(&changed, tree.challenge.as_ref());
    appeared_words(delta).map_or_else(String::new, |(words, _)| format!("\n{words}"))
}

/// What changed since a look: what only moved (pushed down by a menu, up by a card dragged away) didn't change, nor
/// did what was there already outside that look's budget.
fn changed_of(delta: &pw_protocol::delta::TreeDelta) -> Vec<&m::Node> {
    delta
        .upserted
        .iter()
        .filter(|n| !delta.moved.contains(&n.node) && !delta.outside_base.contains(&n.node))
        .collect()
}

/// The words an action's answer says it with, and whether there was more than they name. `None`: nothing changed, or
/// so much that the view itself comes instead.
pub fn appeared_words(delta: &pw_protocol::delta::TreeDelta) -> Option<(String, bool)> {
    let changed = changed_of(delta);
    if changed.is_empty() || changed.len() > APPEARED_VIEW {
        return None;
    }
    let mut lines = Vec::new();
    for n in changed.iter().take(APPEARED_MAX) {
        render_node(n, &Ctx::default(), None, &mut lines);
    }
    let more = changed.len() > APPEARED_MAX;
    if more {
        lines.push(format!(
            "… and {} more: view shows them",
            changed.len() - APPEARED_MAX
        ));
    }
    Some((
        format!("new or changed on the page:\n{}", lines.join("\n")),
        more,
    ))
}

/// New or changed elements listed after an action, at most.
const APPEARED_MAX: usize = 12;
/// More than this: another view, given whole.
const APPEARED_VIEW: usize = 40;

/// The view an action's "new or changed" is computed from: more than an ordinary page's elements (their JSON).
const APPEARED_BUDGET: u64 = 200_000;

/// Every node of a tree, depth first.
fn flat_nodes(nodes: &[m::Node]) -> Vec<&m::Node> {
    let mut out = Vec::new();
    fn walk<'a>(nodes: &'a [m::Node], out: &mut Vec<&'a m::Node>) {
        for n in nodes {
            out.push(n);
            walk(&n.kids, out);
        }
    }
    walk(nodes, &mut out);
    out
}

fn whole_tree(c: &mut Client, page_id: &str) -> Result<m::TreeViewResult, RpcError> {
    c.call::<m::TreeView>(&m::TreeViewParams {
        now: look_now(),
        keys: false,
        page: page(page_id.to_string()),
        budget_bytes: Some(0),
        since: None,
        peek: true,
        find: None,
    })
}

/// What `button` would send: the fields of its form and what the agent pasted on the page, to check first.
fn what_goes_out(all: &[&m::Node], button: &m::Node, page_id: &str, how: &str) -> String {
    let mut lines = Vec::new();
    for n in all
        .iter()
        .filter(|n| n.form.is_some() && n.form == button.form && n.node != button.node)
    {
        render_node(n, &Ctx::default(), None, &mut lines);
    }
    let mut text = format!(
        "not done yet: {how} sends, posts, buys or deletes (“{}”), and can't be taken back. What would go out:",
        button.name
    );
    if lines.is_empty() {
        // No form (a chat's composer): the text box nearest the button is what it sends.
        // The gap between two boxes (0 when they overlap on an axis).
        let gap = |a: [f64; 4], b: [f64; 4]| {
            let dx = (a[0] - (b[0] + b[2])).max(b[0] - (a[0] + a[2])).max(0.0);
            let dy = (a[1] - (b[1] + b[3])).max(b[1] - (a[1] + a[3])).max(0.0);
            (dx * dx + dy * dy).sqrt()
        };
        if let Some(field) = all
            .iter()
            .filter(|n| n.ops.iter().any(|o| o == "fill") && n.state.visible)
            .map(|n| (gap(n.bounds, button.bounds), n))
            .filter(|(d, _)| *d < 300.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, n)| n)
        {
            render_node(field, &Ctx::default(), None, &mut lines);
        }
    }
    if lines.is_empty() {
        text.push_str("\n(no form fields around it; look at the page with view)");
    } else {
        text.push_str(&format!("\n{}", lines.join("\n")));
    }
    if let Some(given) = PASTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(page_id)
    {
        text.push_str(&format!("\nattached by you: {given}"));
        if looks_like_thumbnail(given) {
            text.push_str(THUMBNAIL_NOTE);
        }
        match ATTACHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(page_id)
        {
            Some(shown) => text.push_str(&format!("\nthe page showed it as: {}", shown.join(", "))),
            None => text.push_str("\nthe page showed no image for it: check it's attached"),
        }
    }
    text.push_str(
        "\nCheck it against the task: the right place or person, the right text, the right image or item. If it's \
         right, do it again with confirm: true; if not, fix it first (a thumbnail: open the result and copy the \
         full image).",
    );
    text
}

/// What the agent gave a page (pasted, uploaded) and what the page showed of it, forgotten once it was sent or the
/// page is another document.
fn forget_given(page_id: &str) {
    PASTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(page_id);
    ATTACHED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(page_id);
}

/// A selector that matched nothing: the refs that may be what it was after (for the tool that missed), so the
/// next call uses a ref instead of another guess.
fn selector_miss(c: &mut Client, tool: &str, page_id: &str) -> String {
    let Ok(tree) = whole_tree(c, page_id) else {
        return String::new();
    };
    let all = flat_nodes(&tree.nodes);
    let takes_files = |n: &&&m::Node| n.ops.iter().any(|o| o == "upload");
    let takes_text = |n: &&&m::Node| n.ops.iter().any(|o| o == "fill");
    let fit: Vec<&&m::Node> = match tool {
        "upload" => all.iter().filter(takes_files).collect(),
        "paste" => all
            .iter()
            .filter(|n| takes_files(n) || takes_text(n))
            .collect(),
        "type" | "fill_form" => all.iter().filter(takes_text).collect(),
        _ => Vec::new(),
    };
    let mut lines = Vec::new();
    for n in fit.iter().take(8) {
        render_node(n, &Ctx::default(), None, &mut lines);
    }
    if lines.is_empty() {
        "\nSelectors look inside shadow roots too. Use a ref from view instead of another selector."
            .into()
    } else {
        format!(
            "\nSelectors look inside shadow roots too. Use a ref instead; on this page:\n{}",
            lines.join("\n")
        )
    }
}

/// The journal keeps that a step which can't be taken back was held for a look (`held`) and then done on purpose
/// (`confirmed`): the browser never sees the hold, which happens here. Best effort.
fn held(c: &mut Client, page_id: &str, what: &str, preview: &str) {
    let first = preview.lines().next().unwrap_or_default();
    let _ = c.call::<m::JournalNote>(&m::JournalNoteParams {
        label: "held".into(),
        text: format!("{page_id}: {what} held for a look first. {first}"),
    });
}

fn confirmed(c: &mut Client, page_id: &str, what: &str) {
    let _ = c.call::<m::JournalNote>(&m::JournalNoteParams {
        label: "confirmed".into(),
        text: format!("{page_id}: {what} with confirm: true"),
    });
}

const THUMBNAIL_NOTE: &str =
    " — it looks like a thumbnail (a small preview); the full image is usually one click further";

/// After a field was typed into or a form filled (`field`: one of its fields): the button that sends its form and
/// what it would send, by the browser's own rule (the one that holds the click), so the click can come with
/// `confirm: true` at once. The whole of it once no text field of the form is empty; before that, which button
/// sends it. `None`: the form doesn't send anything that can't be taken back.
fn form_send(
    c: &mut Client,
    page_id: &str,
    field: pw_protocol::types::Target,
    whole: bool,
) -> Result<Option<String>, RpcError> {
    let r = c.call::<m::TreeSends>(&m::TreeDescribeParams {
        page: page(page_id.to_string()),
        target: field,
    })?;
    Ok(r.held.map(|h| held_send_text(&h, whole)))
}

/// `whole`: all of what would go out even with text fields empty (after `fill_form`, which fills what it means to at
/// once); otherwise, while one is empty, only which button sends the form (after `type`, a field at a time).
fn held_send_text(h: &m::HeldSend, whole: bool) -> String {
    let empty = h
        .fields
        .lines()
        .filter(|l| {
            l.split_once(' ').is_some_and(|(role, rest)| {
                matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton")
                    && rest.trim_end().ends_with(':')
            })
        })
        .count();
    let b = h.button.0;
    if empty > 0 && !whole {
        return format!(
            "[{b}] {} “{}” sends this form, which can't be taken back ({empty} text field{} still empty); once it's \
             complete and right, click [{b}] with confirm: true.",
            h.role,
            h.name,
            if empty == 1 { "" } else { "s" }
        );
    }
    format!(
        "[{b}] {} “{}” sends this form, and that can't be taken back. What it would send:\n{}\nIf that matches the \
         task, click [{b}] with confirm: true; if not, fix it first.",
        h.role, h.name, h.fields
    )
}

/// For a click on a button that sends, posts, buys or deletes: what would go out. `None`: an ordinary click.
fn before_it_goes(c: &mut Client, page_id: &str, node: u32) -> Result<Option<String>, RpcError> {
    // The one element first: most clicks aren't sends, and the whole tree of a huge page costs (seconds before
    // a header search per row was fixed: the click timed out before it was sent).
    let d = c.call::<m::TreeDescribe>(&m::TreeDescribeParams {
        page: page(page_id.to_string()),
        target: pw_protocol::types::Target::Ref(pw_protocol::types::NodeRef(node)),
    })?;
    if !d.role.is_empty() && !goes_out(&d.role, &d.name) {
        return Ok(None);
    }
    let tree = whole_tree(c, page_id)?;
    let all = flat_nodes(&tree.nodes);
    Ok(all
        .iter()
        .find(|n| n.node.0 == node)
        .filter(|b| goes_out(&b.role, &b.name))
        .map(|b| what_goes_out(&all, b, page_id, "this click")))
}

/// For Enter in a field (`field`, or the focused one) whose form has a button that sends: what would go out.
fn before_enter(
    c: &mut Client,
    page_id: &str,
    field: Option<u32>,
) -> Result<Option<String>, RpcError> {
    let tree = whole_tree(c, page_id)?;
    let all = flat_nodes(&tree.nodes);
    let Some(f) = all
        .iter()
        .find(|n| field.map_or(n.state.focused, |r| n.node.0 == r))
        .filter(|n| n.form.is_some())
    else {
        return Ok(None);
    };
    Ok(all
        .iter()
        .find(|b| b.form == f.form && goes_out(&b.role, &b.name))
        .map(|b| what_goes_out(&all, b, page_id, "Enter here")))
}

/// A page's answer to opening or loading it: `head`, then what `then` asks for (default its elements), so the
/// model needn't call again to see it.
fn with_page(
    c: &mut Client,
    head: String,
    page_id: &str,
    then: Option<&str>,
    find: Option<&str>,
) -> Result<String, RpcError> {
    let then = then.unwrap_or(if find.is_some() { "read" } else { "view" });
    let (then, words) = split_then(then);
    let find = find.or(words);
    Ok(match shown(c, page_id, then, find)? {
        Some(s) => format!("{head}\n\n{s}"),
        None => head,
    })
}

/// An action's answer: `line`, then the page as `then` asks (`read` / `view`); by default what the action made
/// appear, or when it loaded another page (all of whose elements are new: refs name one element for the tab's
/// life) that page's elements. Saves the look that would otherwise follow.
fn after_action(
    c: &mut Client,
    line: String,
    page_id: &str,
    then: Option<&str>,
    navigated: bool,
) -> Result<String, RpcError> {
    if navigated {
        forget_given(page_id);
    }
    let Some(t) = then.or(navigated.then_some("view")) else {
        return Ok(format!("{line}{}", appeared(c, page_id)));
    };
    let (t, find) = split_then(t);
    let mut s = match shown(c, page_id, t, find) {
        Ok(Some(s)) => format!("{line}\n\n{s}"),
        Ok(None) => line,
        // The action is done: an error here would read as a failed click, and a send clicked again.
        Err(e) => format!(
            "{line}\n(done; the page could not be shown: {}. Look with {t}; don't do it again)",
            e.message
        ),
    };
    if navigated && t != "view" {
        s.push_str("\n(another page now: refs from before it are gone; view gives its elements)");
    }
    // Another page, shown by its elements: its words too when they are few (a confirmation, an error, an empty
    // result), the read that would otherwise come next.
    // Only where the view itself is short: a long page's text wouldn't be short, and reading it costs.
    if navigated
        && then.is_none()
        && s.len() < SHORT_PAGE_VIEW
        && let Some(text) = short_text(c, page_id)
    {
        s.push_str(&format!("\n\n{text}"));
    }
    Ok(s)
}

/// A page's whole main text when it is short (`SHORT_TEXT`), as `text_words` has it, `None` otherwise.
fn short_text(c: &mut Client, page_id: &str) -> Option<String> {
    let r = c
        .call::<m::TreeRead>(&m::TreeReadParams {
            now: true,
            page: page(page_id.to_string()),
            format: m::ReadFormat::Markdown,
            max_bytes: Some(SHORT_TEXT),
            find: None,
            // Given only when it is short: until it is here, nobody knows.
            peek: true,
        })
        .ok()?;
    text_words(&r)
}

/// The words of the page an action led to, when all of them came: they stand under its elements.
pub fn text_words(r: &m::TreeReadResult) -> Option<String> {
    let text = r.text.trim();
    (r.blob.is_none() && r.outline.is_empty() && !text.is_empty())
        .then(|| format!("its text:\n{text}"))
}

/// A page's text up to this much comes with an action that led to it.
const SHORT_TEXT: u64 = 800;
/// Its text is read only when the answer with its view is shorter than this.
const SHORT_PAGE_VIEW: usize = 3000;

/// Whether an action left the page on another document, all of whose elements are new: the document its state
/// is from against the one the agent's last view (its refs) came from; without such a view, whether the address
/// changed. A route change within the page (`pushState`, a `#`) keeps the document, and its refs still act.
fn new_document(c: &Client, page_id: &str, r: &m::ActionResult) -> bool {
    let doc =
        |s: &pw_protocol::types::StateToken| s.0.split('.').next().unwrap_or_default().to_string();
    match c.last_view(page_id) {
        Some(seen) => doc(&seen) != doc(&r.state),
        None => r.effects.nav.is_some(),
    }
}

/// A `then` the model gave, refused before anything is done with it.
/// Scrolls the page down until two scrolls in a row find the end (a slow list gets a second look), and says how it
/// went: how many scrolls, how many new items, and whether it stopped short.
fn scroll_to_end(c: &mut Client, page_id: &str) -> Result<String, RpcError> {
    let started = std::time::Instant::now();
    let (mut times, mut items, mut ends) = (0, 0i64, 0);
    let mut last = String::new();
    while times < SCROLL_TO_END_TIMES && started.elapsed() < SCROLL_TO_END_FOR {
        let r = c.call::<m::ActScroll>(&m::ActScrollParams {
            page: page(page_id.to_string()),
            target: None,
            dx: 0.0,
            dy: 100_000.0,
            meta: CallMeta::default(),
        })?;
        times += 1;
        last = r.effects.scrolled.unwrap_or_default();
        items += last
            .split("; ")
            .find_map(|w| w.strip_suffix(" new items came")?.parse::<i64>().ok())
            .unwrap_or(0);
        if last.contains("at the end of the page") {
            ends += 1;
            if ends == 2 {
                return Ok(format!(
                    "scrolled to the end: {times} scrolls, {items} new items came"
                ));
            }
        } else if last.contains("scrolls inside a box") {
            return Ok(format!(
                "scrolled {times} times, {items} new items came; then: {last}"
            ));
        } else {
            ends = 0;
        }
    }
    Ok(format!(
        "stopped after {times} scrolls ({} s), {items} new items came; more may come: {last}",
        started.elapsed().as_secs()
    ))
}

fn check_then(then: Option<&str>) -> Result<(), RpcError> {
    match then.map(split_then) {
        None | Some(("view" | "read", _) | ("none", None)) => Ok(()),
        Some(_) => Err(invalid(&format!(
            "unknown `then`: `{}` (view, read or none; words after read / view keep the parts with them)",
            then.unwrap_or_default()
        ))),
    }
}

/// `then` as what to show and the words to look for: `read Version` is a read of the parts with “Version”.
fn split_then(then: &str) -> (&str, Option<&str>) {
    let then = then.trim();
    match then.split_once(char::is_whitespace) {
        Some((mode, words)) if !words.trim().is_empty() => (mode, Some(words.trim())),
        _ => (then, None),
    }
}

/// The page as `then` asks: its elements (`view`), its content (`read`, only the parts with `find`'s words when
/// given), or nothing (`none`).
fn shown(
    c: &mut Client,
    page_id: &str,
    then: &str,
    find: Option<&str>,
) -> Result<Option<String>, RpcError> {
    check_then(Some(then))?;
    Ok(Some(match then {
        "none" => return Ok(None),
        "view" => {
            let tree = c.call::<m::TreeView>(&m::TreeViewParams {
                now: look_now(),
                keys: false,
                page: page(page_id.to_string()),
                // What `view` shows: a long list cut shorter here only brought a `view` turn after it.
                budget_bytes: None,
                since: None,
                peek: false,
                find: find.map(str::to_string),
            })?;
            match find {
                // As the `view` tool says it: only the elements with the words, and no "last view" (it isn't one).
                Some(words) if tree.nodes.is_empty() => none_with(words, &tree),
                Some(words) => format!("elements with “{words}”:\n{}", render_tree(&tree)),
                None => {
                    c.set_last_view(page_id, tree.state.clone());
                    render_tree(&tree)
                }
            }
        }
        "read" => {
            let r = c.call::<m::TreeRead>(&m::TreeReadParams {
                peek: false,
                now: look_now(),
                page: page(page_id.to_string()),
                format: m::ReadFormat::Markdown,
                max_bytes: Some(OPEN_READ_BUDGET),
                find: find.map(str::to_string),
            })?;
            render_read(&r, find, PART_BY_READ)
        }
        _ => unreachable!("checked above"),
    }))
}

/// What `then=read` (opening a page, or after an action) shows of its content: less than `read` alone, enough to
/// decide. On real pages what an answer needed was at the top or came with `find`: 8 KB cost 29% more input with
/// the same answers.
const OPEN_READ_BUDGET: u64 = 4000;
/// `read` with `find` and no `max_bytes`: the parts with the words up to this much (more words narrow it).
const FIND_BUDGET: u64 = 6000;

/// How to get a part of what a cut left out, for a page still open, and for one `read_pages` closed again.
const PART_BY_READ: &str =
    "Not in this part? read with find (words, or a heading) gets the part you need";
const PART_BY_OPEN: &str =
    "Not in this part? open_page with find (words, or a heading) gets the part you need";

/// A read's answer: its text, and what it doesn't show — how much a cut left out and where that is, what `find`
/// didn't find. `part`: how to get a part of the rest.
fn read_text(r: &m::TreeReadResult, find: Option<&str>, part: &str) -> String {
    let mut s = read_text_of(r, find, part);
    if let Some(c) = &r.challenge {
        s = format!("{}\n\n{s}", check_line(c, "stands in this page's place"));
    } else if r.no_text && r.still_loading.is_none() {
        s.push_str(
            &match (r.status, r.document.as_deref().and_then(wordless)) {
                (Some(status), _) => format!("\n(the page shows no text: {})", answered(status)),
                (None, Some(what)) => format!("\n(the page is {what})"),
                (None, None) => {
                    "\n(the page shows no text now: it may still be coming, or stand in pictures)"
                        .into()
                }
            },
        );
    }
    if r.whole_text && find.is_none() {
        s.push_str(
            "\n(this is the page's whole visible text: its content couldn't be told from its menus)",
        );
    }
    if let (Some(n), None) = (r.shows, find) {
        s.push_str(&format!(
            "\n(the page's main content; it shows more, {} of text in all: format=text has it)",
            size(n)
        ));
    }
    if let Some(name) = &r.dialog {
        s.push_str(&format!(
            "\n(a dialog is open over the page and isn't in this text: “{name}”; view has its elements)"
        ));
    }
    if let Some(what) = &r.still_loading {
        s.push_str(&still_loading(what));
    } else if r.still_changing {
        s.push_str(STILL_CHANGING);
    }
    s
}

/// A read's answer, and what the page needs of the session (`note_needs`).
fn render_read(r: &m::TreeReadResult, find: Option<&str>, part: &str) -> String {
    note_needs(&[], r.challenge.as_ref());
    read_text(r, find, part)
}

/// A check on a page (a CAPTCHA, a one-time code), as a look says it. `at`: where it is.
fn check_line(c: &m::Challenge, at: &str) -> String {
    let kind = c.kind.replace('_', " ");
    let what = match c.provider.as_deref() {
        Some(p) => format!("a {kind} check ({p})"),
        None => format!("a {kind} check"),
    };
    match &c.handler {
        Some(h) => {
            format!("⚠ {what} {at} is with the challenge handler `{h}`: wait until it is done")
        }
        None => format!(
            "⚠ {what} {at}: don't try to solve it; ask the user (ask_user_help), or stop the task here"
        ),
    }
}

/// Said after a look at a page still loading: what it waits for, and that the rest is still to come.
fn still_loading(what: &str) -> String {
    format!("\n(the page is still loading: still waiting for {what}; look again in a few seconds)")
}

/// What a document is that has no words of its own, by its type: a picture, a film, a sound.
fn wordless(mime: &str) -> Option<&str> {
    match mime.split('/').next() {
        Some("image") => Some("a picture; screenshot shows it"),
        Some("video" | "audio") => Some(mime),
        _ => None,
    }
}

/// What a document is that isn't a web page, by its type, and what looks into it.
fn other_document(mime: &str) -> String {
    if let Some(what) = wordless(mime) {
        return what.into();
    }
    let what = match mime {
        "application/pdf" => "a PDF",
        m if m.contains("xml") => "an XML file",
        m => m,
    };
    format!("{what}, not a web page; read gives its text")
}

/// What an error a page came with says of it, where the page itself shows nothing.
fn answered(status: u16) -> String {
    match status {
        429 | 503 => {
            format!("the site refused it with error {status}; slow down before asking again")
        }
        _ => format!("the site answered with error {status}"),
    }
}

/// `PUROWSER_MCP_LOOK_NOW=1`: every view and read (the `then` of actions too) looks at once, without waiting for a
/// just-loaded page to settle (benchmarks compare the two).
fn look_now() -> bool {
    std::env::var("PUROWSER_MCP_LOOK_NOW").is_ok_and(|v| v == "1")
}

/// Said after a look at a page that was still filling itself in when the wait for it ended.
const STILL_CHANGING: &str = "\n(the page had just loaded and was still changing: parts may still be coming; look again for them)";

/// A size in bytes, as an answer says it.
fn size(n: u64) -> String {
    if n < 1000 {
        format!("{n} B")
    } else {
        format!("{} KB", (n + 500) / 1000)
    }
}

fn read_text_of(r: &m::TreeReadResult, find: Option<&str>, part: &str) -> String {
    let cut = |r: &m::TreeReadResult| {
        r.blob
            .as_ref()
            .map(|b| (size(r.text.len() as u64), size(b.bytes)))
    };
    let (Some(found), Some(words)) = (&r.found, find) else {
        let mut s = r.text.clone();
        if let Some((shown, all)) = cut(r) {
            s.push_str(&format!("\n[… cut at {shown} of {all}"));
            if !r.outline.is_empty() {
                s.push_str(&format!("; further on: {}", r.outline.join(" · ")));
            }
            s.push_str(&format!(". {part}]"));
        }
        return s;
    };
    if found.parts == 0 {
        let mut s = format!("nothing on the page has “{words}”");
        if !r.outline.is_empty() {
            s.push_str(&format!("; its headings: {}", r.outline.join(" · ")));
        }
        s.push_str(" (other words, or a heading, may find it)");
        return s;
    }
    let parts = format!(
        "{} part{}",
        found.parts,
        if found.parts == 1 { "" } else { "s" }
    );
    let place = if found.whole_text {
        " (in the page's menus, footer or sidebar, not its main content)"
    } else {
        ""
    };
    let mut s = if found.partial {
        let nowhere = if found.missing.is_empty() {
            String::new()
        } else {
            format!(" (“{}” is nowhere on it)", found.missing.join("”, “"))
        };
        format!(
            "no part has all of “{words}”{nowhere}; the {parts} with the most of them{place}:\n\n"
        )
    } else {
        format!("{parts} with “{words}”{place}:\n\n")
    };
    s.push_str(&r.text);
    if let Some((shown, all)) = cut(r) {
        s.push_str(&format!(
            "\n[… cut at {shown} of {all}: more words narrow it]"
        ));
    }
    s
}

fn page_line(p: &m::PageInfo) -> String {
    format!(
        "page {} — {} — {}{}{}",
        p.page,
        p.title,
        p.url,
        if p.asleep {
            " (asleep: the next call wakes it)"
        } else if p.loading {
            " (loading)"
        } else {
            ""
        },
        readiness_note(p.readiness.as_ref()) + &refused_note(p)
    )
}

fn nav_line(r: &m::NavResult) -> String {
    format!(
        "at {} (state {}){}",
        r.url,
        r.state,
        readiness_note(r.readiness.as_ref())
    )
}

/// What the site refused of a page: the page itself, or data requests of its own. What it shows then isn't what was
/// asked for, and the page rarely says so.
fn refused_note(p: &m::PageInfo) -> String {
    let wait = p
        .retry_after_s
        .map(|s| format!(", it asks to wait {s} s"))
        .unwrap_or_default();
    match (p.status, p.refused) {
        (Some(s @ (429 | 503)), _) => {
            format!(" (the site refused this page: {s}{wait}; slow down before asking again)")
        }
        (_, Some(n)) => format!(
            " (the site refused {n} of this page's own data request{}: what it shows may be missing; slow down, \
             then reload)",
            if n == 1 { "" } else { "s" }
        ),
        _ => String::new(),
    }
}

/// How far a file has come, and where it is.
fn download_words(d: &m::Download) -> String {
    match (&d.error, d.done) {
        (Some(why), _) => format!("the download of {} failed: {why}", d.path),
        (None, true) => format!("downloaded {} ({})", d.path, size(d.bytes)),
        (None, false) => format!(
            "downloading {} ({} so far; the file is there once all of it has come)",
            d.path,
            size(d.bytes)
        ),
    }
}

/// " (not ready: still waiting for …)" when a load was handed over before its content showed; and when a page
/// that came with its text was handed over while its own site's data requests were still in flight. Of an address that gave
/// a file, the file.
fn readiness_note(r: Option<&m::Readiness>) -> String {
    match r {
        Some(m::Readiness {
            downloaded: Some(d),
            ..
        }) => format!(
            " (the address gave a file, not a page: {})",
            download_words(d)
        ),
        Some(r) if !r.ready => format!(
            " (not ready after {} ms: still waiting for {})",
            r.ms,
            r.waiting_for.as_deref().unwrap_or("the page")
        ),
        Some(m::Readiness {
            in_flight: Some(n), ..
        }) => format!(
            " ({n} data request{} of this site still in flight: more may arrive)",
            if *n == 1 { "" } else { "s" }
        ),
        _ => String::new(),
    }
}

fn action_line(verb: &str, r: &m::ActionResult) -> String {
    let mut s = verb.to_string();
    if let Some(n) = r.resolved {
        s.push_str(&format!(" [{}]", n.0));
    }
    if !r.trusted {
        s.push_str(" (script)");
    }
    if let Some(url) = &r.effects.nav {
        s.push_str(&format!("; navigated to {url}"));
    }
    for d in &r.effects.dialogs {
        hint(Hint::Needs("dialogs"));
        s.push_str(&format!(
            "; dialog open ({d}) — answer it with the dialog tool"
        ));
    }
    for n in &r.applied_notes {
        s.push_str(&format!(
            "; note {} applied (waited {} ms)",
            n.id, n.waited_ms
        ));
    }
    if !r.effects.pages.is_empty() {
        let pages: Vec<&str> = r.effects.pages.iter().map(|p| p.0.as_str()).collect();
        s.push_str(&format!("; opened {}", pages.join(", ")));
    }
    for d in &r.effects.downloaded {
        s.push_str(&format!("; {}", download_words(d)));
    }
    for i in &r.effects.images {
        s.push_str(&format!("; the page shows a new image: {i}"));
    }
    for said in &r.effects.said {
        s.push_str(&format!("; new in {said}"));
    }
    if r.effects.file_chooser {
        hint(Hint::Needs("files"));
        let on = r
            .resolved
            .map(|n| format!(" [{}]", n.0))
            .unwrap_or_default();
        s.push_str(&format!(
            "; it opened a file chooser (cancelled): give the files with upload on the same element{on}"
        ));
    }
    for ui in &r.effects.blocked_ui {
        if ui.starts_with("a copy to the clipboard") {
            s.push_str("; the page copied something to the clipboard: kept off the user's clipboard (read it from the page instead)");
        } else {
            s.push_str(&format!(
                "; it opened {ui}, closed since it would show on the user's screen: set the value with select or type"
            ));
        }
    }
    s
}

/// After a paste or an upload: whether the page shows what it was given, so the model knows instead of guessing
/// (a site that took the file shows its preview; one that didn't shows nothing new).
fn attach_line(verb: &str, r: &m::ActionResult, page_id: &str, what: Option<String>) -> String {
    let mut line = action_line(verb, r);
    if !r.effects.files.is_empty() {
        line.push_str(&format!(
            "; the file input holds {}",
            r.effects.files.join(", ")
        ));
    }
    if r.effects.images.is_empty() && !r.effects.files.is_empty() {
        line.push_str(" (the page shows no image of it: not every site previews files)");
    } else if r.effects.images.is_empty() {
        line.push_str(
            "; no new image came up on the page: it may not have taken it here. Look (view, or screenshot) \
             before sending; a button that opens a file chooser (`upload here` in view) takes files with upload",
        );
    } else {
        ATTACHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(page_id.to_string(), r.effects.images.clone());
    }
    if let Some(w) = what {
        PASTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(page_id.to_string(), w);
    }
    line
}

fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// What a page shows that only an optional group's tools handle, as hints that turn the group on: a password field
/// or a code to enter (`credentials`), a file field (`files`).
fn note_needs(nodes: &[&m::Node], challenge: Option<&m::Challenge>) {
    for n in nodes {
        if n.ops.iter().any(|o| o == "secret") {
            hint(Hint::Needs("credentials"));
        }
        if n.ops.iter().any(|o| o == "upload") {
            hint(Hint::Needs("files"));
        }
    }
    // A code to enter, or a check only the user can pass (ask_user_help).
    if challenge.is_some_and(|c| c.kind == "two_factor" || c.handler.is_none()) {
        hint(Hint::Needs("credentials"));
    }
}

pub fn render_tree(t: &m::TreeViewResult) -> String {
    let mut shown = flat_nodes(&t.nodes);
    if let Some(d) = &t.delta {
        shown.extend(d.upserted.iter());
    }
    note_needs(&shown, t.challenge.as_ref());
    tree_words(t)
}

/// The words `view` answers with for a `tree.view` result, `find` the words looked for if any. It only writes: no
/// session hears of it (`render_tree` notes what the page needs).
pub fn view_words(t: &m::TreeViewResult, find: Option<&str>) -> String {
    match find {
        Some(words) if t.nodes.is_empty() => none_with(words, t),
        Some(words) => format!("elements with “{words}”:\n{}", tree_words(t)),
        None => tree_words(t),
    }
}

/// The words `read` answers with for a `tree.read` result.
pub fn read_words(r: &m::TreeReadResult, find: Option<&str>) -> String {
    read_text(r, find, PART_BY_READ)
}

/// What a look for elements with `words` says when there are none, with what may stand in their way: a page that is
/// still loading, a check in its place.
fn none_with(words: &str, t: &m::TreeViewResult) -> String {
    let mut s = format!(
        "no element has “{words}” in its name or heading (read with find looks in the page's text)"
    );
    if let Some(what) = &t.still_loading {
        s.push_str(&still_loading(what));
    }
    if let Some(c) = &t.challenge {
        s.push_str(&format!("\n{}", check_line(c, "on this page")));
    }
    s
}

fn tree_words(t: &m::TreeViewResult) -> String {
    if let Some(d) = &t.delta {
        let mut s = render_delta(t, d);
        if let Some(what) = &t.still_loading {
            s.push_str(&still_loading(what));
        }
        return s;
    }
    let mut lines = vec![format!("state {}", t.state)];
    if let Some(what) = &t.still_loading {
        lines.push(still_loading(what).trim().to_string());
    } else if t.still_changing {
        lines.push(STILL_CHANGING.trim().to_string());
    }
    if let Some(c) = &t.challenge {
        lines.push(check_line(c, "on this page"));
    }
    let ctx = Ctx {
        tall: t.viewport[1],
        ..Ctx::for_nodes(&t.nodes)
    };
    if !ctx.legend.is_empty() {
        let mut keys: Vec<(&String, &String)> = ctx.legend.iter().collect();
        keys.sort_by(|a, b| a.1.len().cmp(&b.1.len()).then(a.1.cmp(b.1)));
        let defs: Vec<String> = keys
            .iter()
            .map(|(d, k)| format!("{k} = {}", quote(d)))
            .collect();
        lines.push(format!("descriptions: {}", defs.join(", ")));
    }
    // Grouped by where they are on the page (a line when that changes) when that is shorter than
    // flagging each node that is off screen.
    let tall = t.viewport[1];
    let off = t.nodes.iter().filter(|n| !n.state.in_viewport).count();
    let changes = 1 + t
        .nodes
        .windows(2)
        .filter(|w| place_of(&w[0], tall) != place_of(&w[1], tall))
        .count();
    let group = off > 0 && off * " (offscreen)".len() > changes * Place::On.line().len();
    let mut place = None;
    let mut heading = None;
    let gaps: std::collections::HashMap<u32, u32> =
        t.gaps.iter().map(|g| (g.before.0, g.left_out)).collect();
    for n in &t.nodes {
        let at = place_of(n, tall);
        if group && Some(at) != place {
            place = Some(at);
            lines.push(at.line().into());
            // The section heading again under the new group.
            heading = None;
        }
        // Group nodes under their section heading: one line per heading change, not per node.
        if n.heading != heading {
            heading = n.heading;
            if let Some(h) = n.heading.and_then(|i| t.headings.get(i as usize)) {
                lines.push(format!("## {h}"));
            }
        }
        // A hole in what's listed (the budget kept what's on screen): the elements in between aren't gone.
        if let Some(k) = gaps.get(&n.node.0) {
            lines.push(format!("… {k} more here"));
        }
        render_node(n, &ctx, place, &mut lines);
    }
    if t.nodes.is_empty() && !t.truncated {
        lines.push(match (t.status, &t.document) {
            (Some(status), _) => format!("(no elements: {})", answered(status)),
            (None, Some(mime)) => format!("(no elements: {})", other_document(mime)),
            (None, None) => "(no elements)".into(),
        });
    }
    if !t.notes.is_empty() {
        lines.push("your notes for this page:".into());
        lines.extend(t.notes.iter().map(|n| format!("  {}", note_line(n))));
    }
    if t.truncated {
        let under = if t.outline.is_empty() {
            String::new()
        } else {
            format!(" (under: {})", t.outline.join(" · "))
        };
        let holes = if t.gaps.is_empty() {
            ""
        } else {
            " (“… N more here” marks where some were left out)"
        };
        lines.push(format!(
            "… more elements past the budget{under}{holes}: view with find (words, or a heading) gives the ones \
             you need"
        ));
        for f in &t.forms_beyond {
            let fields: Vec<String> = f
                .fields
                .iter()
                .map(|x| format!("[{}] {} \"{}\"", x.node.0, x.role, x.name))
                .collect();
            // A form with no name of its own is named "form".
            let what = if f.name == "form" {
                "a form".to_string()
            } else {
                format!("form “{}”", f.name)
            };
            lines.push(format!("further down, {what}: {}", fields.join(", ")));
        }
    }
    lines.join("\n")
}

/// One line per note: `n3 pacing click [button "Buy"] rule {…} (rate_limited) @ origin example.com`.
fn note_line(n: &pw_protocol::notes::Note) -> String {
    let enum_text = |v: Value| v.as_str().map(str::to_owned).unwrap_or_default();
    let mut s = format!(
        "{} {}",
        n.id,
        enum_text(serde_json::to_value(n.spec.kind).unwrap_or_default())
    );
    if let Some(a) = n.spec.action {
        s.push_str(&format!(
            " {}",
            enum_text(serde_json::to_value(a).unwrap_or_default())
        ));
    }
    if let Some(t) = &n.spec.target {
        s.push_str(&format!(
            " target {}",
            serde_json::to_string(t).unwrap_or_default()
        ));
    }
    let rule = serde_json::to_string(&n.spec.rule).unwrap_or_default();
    if rule != "{}" {
        s.push_str(&format!(" rule {rule}"));
    }
    s.push_str(&format!(
        " ({}) scope {}",
        enum_text(serde_json::to_value(n.spec.reason).unwrap_or_default()),
        serde_json::to_string(&n.spec.scope).unwrap_or_default()
    ));
    s
}

fn render_delta(t: &m::TreeViewResult, d: &pw_protocol::delta::TreeDelta) -> String {
    if d.is_empty() {
        return format!("state {} — no changes since your last view", t.state);
    }
    let mut lines = vec![format!("state {} — changes since your last view", t.state)];
    if !d.removed.is_empty() {
        let gone: Vec<String> = d.removed.iter().map(|r| format!("[{}]", r.0)).collect();
        lines.push(format!("removed: {}", gone.join(" ")));
    }
    let (moved, changed): (Vec<&m::Node>, Vec<&m::Node>) =
        d.upserted.iter().partition(|n| d.moved.contains(&n.node));
    if !changed.is_empty() {
        lines.push("new or changed:".into());
        for n in changed {
            render_node(n, &Ctx::default(), None, &mut lines);
        }
    }
    if !moved.is_empty() {
        let refs: Vec<String> = moved.iter().map(|n| format!("[{}]", n.node.0)).collect();
        lines.push(format!("moved, otherwise the same: {}", refs.join(" ")));
    }
    if d.order.is_some() {
        lines
            .push("(elements were reordered; call view without changes for the full order)".into());
    }
    lines.join("\n")
}

/// Where a node is: above the screen, on it, beside it (the later months of a calendar, a strip's later cards), or
/// below it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Above,
    On,
    Beside,
    Below,
}

impl Place {
    fn line(self) -> &'static str {
        match self {
            Place::Above => "— above the screen —",
            Place::On => "— on screen —",
            Place::Beside => "— beside the screen —",
            Place::Below => "— below the screen —",
        }
    }
}

/// `tall`: the height of the viewport.
fn place_of(n: &m::Node, tall: f64) -> Place {
    let [_, y, _, h] = n.bounds;
    if n.state.in_viewport {
        Place::On
    } else if y + h > 0.0 && y < tall {
        Place::Beside
    } else if y < 0.0 {
        Place::Above
    } else {
        Place::Below
    }
}

/// What a whole view's rendering shares: short keys for descriptions many elements repeat word for word ("External
/// link (opens in new tab)").
#[derive(Default)]
struct Ctx {
    legend: std::collections::HashMap<String, String>,
    /// Items (`within` targets) whose name is just the names of what is in them, in order.
    named_by_kids: std::collections::HashSet<u32>,
    /// Items that hold one element and say nothing of their own (no name past it, nothing to do on them): their
    /// line and the element's "in" tell nothing (a list of links, one per item), so both are left out.
    lone_items: std::collections::HashSet<u32>,
    /// The height of the viewport, for where an element is ([`place_of`]).
    tall: f64,
}

impl Ctx {
    fn for_nodes(nodes: &[m::Node]) -> Self {
        fn walk<'a>(ns: &'a [m::Node], counts: &mut std::collections::HashMap<&'a str, usize>) {
            for n in ns {
                if let Some(d) = shown_description(n) {
                    *counts.entry(d).or_default() += 1;
                }
                walk(&n.kids, counts);
            }
        }
        let mut counts = std::collections::HashMap::new();
        walk(nodes, &mut counts);
        // Worth a key: said at least three times, and longer than its key.
        let mut repeated: Vec<&str> = counts
            .into_iter()
            .filter(|(d, c)| *c >= 3 && d.len() > 8)
            .map(|(d, _)| d)
            .collect();
        repeated.sort();
        // What each item holds, in order, to tell which items' names only repeat it.
        fn gather<'a>(ns: &'a [m::Node], all: &mut Vec<&'a m::Node>) {
            for n in ns {
                all.push(n);
                gather(&n.kids, all);
            }
        }
        let mut all = Vec::new();
        gather(nodes, &mut all);
        let mut inside: std::collections::HashMap<u32, Vec<&str>> =
            std::collections::HashMap::new();
        for n in &all {
            if let Some(w) = n.within {
                inside.entry(w).or_default().push(&n.name);
            }
        }
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let named_by_kids: std::collections::HashSet<u32> = all
            .iter()
            .filter(|n| {
                inside.get(&n.node.0).is_some_and(|names| {
                    let own = words(&n.name);
                    !own.is_empty() && own == words(&names.join(" "))
                })
            })
            .map(|n| n.node.0)
            .collect();
        let lone_items = all
            .iter()
            .filter(|n| {
                inside.get(&n.node.0).is_some_and(|kids| kids.len() == 1)
                    && (n.name.trim().is_empty() || named_by_kids.contains(&n.node.0))
                    && n.ops.is_empty()
                    && n.notes.is_empty()
            })
            .map(|n| n.node.0)
            .collect();
        Self {
            lone_items,
            legend: repeated
                .into_iter()
                .enumerate()
                .map(|(i, d)| (d.to_owned(), format!("d{}", i + 1)))
                .collect(),
            named_by_kids,
            tall: 0.0,
        }
    }
}

/// A node's description unless its name already says it.
fn shown_description(n: &m::Node) -> Option<&str> {
    let d = n.description.as_deref()?.trim();
    (!d.is_empty() && !n.name.to_lowercase().contains(&d.to_lowercase())).then_some(d)
}

/// Text fields: being editable is what they are; only one that isn't says so.
fn text_field(n: &m::Node) -> bool {
    matches!(n.role.as_str(), "textbox" | "searchbox")
}

fn render_node(n: &m::Node, ctx: &Ctx, place: Option<Place>, lines: &mut Vec<String>) {
    if ctx.lone_items.contains(&n.node.0) {
        for k in &n.kids {
            render_node(k, ctx, place, lines);
        }
        return;
    }
    let editable = n.ops.iter().any(|o| o == "fill");
    // An unnamed element shows no empty quotes.
    let mut s = if ctx.named_by_kids.contains(&n.node.0) || n.name.is_empty() {
        format!("[{}] {}", n.node.0, n.role)
    } else {
        format!("[{}] {} {}", n.node.0, n.role, quote(&n.name))
    };
    if let Some(v) = &n.value {
        // An empty field shows no value.
        if !(v.is_empty() && editable) {
            s.push_str(&format!(" value={}", quote(v)));
        }
    }
    if let Some(u) = &n.url {
        s.push_str(&format!(" → {u}"));
    }
    if !n.options.is_empty() {
        let shown: Vec<String> = n.options.iter().map(|o| quote(o)).collect();
        let more = n
            .option_count
            .map(|c| format!(", … ({c} in all)"))
            .unwrap_or_default();
        s.push_str(&format!(" options {}{more}", shown.join(", ")));
    }
    if let Some(w) = n.within.filter(|w| !ctx.lone_items.contains(w)) {
        s.push_str(&format!(" · in [{w}]"));
    }
    // In a frame of another site: what is typed here goes to that site, not the page's.
    if let Some(site) = &n.frame {
        s.push_str(&format!(" · {site}'s frame"));
    }
    let st = &n.state;
    let mut flags = Vec::new();
    if !st.enabled {
        flags.push("disabled");
    }
    if st.focused {
        flags.push("focused");
    }
    if st.checked == Some(true) {
        flags.push("checked");
    }
    flags.extend(st.aria.iter().map(String::as_str));
    if st.obscured == Some(true) {
        flags.push("obscured");
    }
    // Within a group of lines (`place`) only a node elsewhere says where it is.
    match place {
        Some(p) if p != place_of(n, ctx.tall) && st.in_viewport => flags.push("on screen"),
        Some(p) if p != place_of(n, ctx.tall) => flags.push("offscreen"),
        None if !st.in_viewport => flags.push("offscreen"),
        _ => {}
    }
    if editable && !text_field(n) {
        flags.push("editable");
    }
    if n.ops.iter().any(|o| o == "upload") {
        flags.push("upload here");
    }
    if !editable && text_field(n) {
        flags.push("read-only");
    }
    if !flags.is_empty() {
        s.push_str(&format!(" ({})", flags.join(", ")));
    }
    if let Some(d) = shown_description(n) {
        match ctx.legend.get(d) {
            Some(key) => s.push_str(&format!(" — {key}")),
            None => s.push_str(&format!(" — {}", quote(d))),
        }
    }
    if let Some(f) = &n.form {
        s.push_str(&format!(" · form {}", quote(f)));
    }
    if let Some(r) = &n.region {
        s.push_str(&format!(" · {r}"));
    }
    if !n.notes.is_empty() {
        s.push_str(&format!(" · your note {}", n.notes.join(", ")));
    }
    lines.push(s);
    for k in &n.kids {
        render_node(k, ctx, place, lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a read says beside the page's text: that the text is the whole page's, that there is none, that a dialog is
    /// open over it, and that a check stands in the page's place.
    #[test]
    fn a_read_says_what_its_text_is() {
        let said = |v: Value| {
            let mut read = serde_json::json!({"state": "s:1", "text": "# Tides"});
            read.as_object_mut()
                .unwrap()
                .extend(v.as_object().unwrap().clone());
            read_text(&serde_json::from_value(read).unwrap(), None, PART_BY_READ)
        };
        let check = serde_json::json!({"page": "p1.2", "kind": "captcha", "provider": "cloudflare", "owner": "a"});
        assert_eq!(said(serde_json::json!({})), "# Tides");
        assert!(said(serde_json::json!({"whole_text": true})).contains("whole visible text"));
        assert!(said(serde_json::json!({"no_text": true})).contains("shows no text now"));
        let of = |mime: &str| said(serde_json::json!({"no_text": true, "document": mime}));
        assert_eq!(
            of("image/png"),
            "# Tides\n(the page is a picture; screenshot shows it)"
        );
        assert_eq!(of("video/mp4"), "# Tides\n(the page is video/mp4)");
        assert!(
            of("application/json").contains("shows no text now"),
            "an empty file"
        );
        assert!(
            said(serde_json::json!({"shows": 4516})).contains("it shows more, 5 KB of text in all")
        );
        assert!(
            said(serde_json::json!({"dialog": "Where to?"}))
                .contains("isn't in this text: “Where to?”")
        );
        let instead = said(serde_json::json!({"challenge": check, "no_text": true}));
        assert!(
            instead.starts_with("⚠ a captcha check (cloudflare) stands in this page's place:"),
            "{instead}"
        );
        assert!(!instead.contains("shows no text"), "{instead}");
    }

    /// A look at a page whose next document hasn't come says so: a read (even an empty one), a whole view, and a view
    /// of changes since the last one (what an action's view is).
    #[test]
    fn a_look_at_a_page_still_arriving_says_so() {
        let read: m::TreeReadResult = serde_json::from_value(serde_json::json!({
            "state": "s:1", "text": "", "still_loading": "the page itself (the site hasn't answered yet)"
        }))
        .unwrap();
        let text = read_text(&read, None, PART_BY_READ);
        assert!(
            text.contains("still loading: still waiting for the page itself"),
            "{text}"
        );
        let view = serde_json::json!({
            "state": "s:2", "viewport": [800.0, 600.0, 0.0, 0.0], "nodes": [], "truncated": false,
            "still_loading": "the page itself (the site hasn't answered yet)"
        });
        let whole: m::TreeViewResult = serde_json::from_value(view.clone()).unwrap();
        assert!(
            render_tree(&whole).contains("still loading"),
            "{}",
            render_tree(&whole)
        );
        let mut changes = view;
        changes["delta"] = serde_json::json!({});
        let changes: m::TreeViewResult = serde_json::from_value(changes).unwrap();
        let text = render_tree(&changes);
        assert!(text.contains("no changes since your last view"), "{text}");
        assert!(text.contains("still loading"), "{text}");
    }

    /// A form's held send after a field action: after `type`, which button sends it while text fields are empty and
    /// the whole of what would go once none is; after `fill_form`, the whole of it; with the click to confirm.
    #[test]
    fn a_held_send_shows_all_of_it_once_the_form_is_complete() {
        let held = |fields: &str| m::HeldSend {
            button: pw_protocol::types::NodeRef(42),
            role: "button".into(),
            name: "Request access".into(),
            fields: fields.into(),
        };
        let half = held_send_text(
            &held("textbox “Team”: Rust\ntextbox “Email”: \ncheckbox “Terms”: "),
            false,
        );
        assert!(half.contains("1 text field still empty"), "{half}");
        assert!(half.contains("click [42] with confirm: true"), "{half}");
        assert!(!half.contains("What it would send"), "{half}");
        let full = held_send_text(&held("textbox “Team”: Rust\ntextbox “Email”: a@b.c"), false);
        assert!(
            full.contains("What it would send:\ntextbox “Team”: Rust"),
            "{full}"
        );
        assert!(full.contains("click [42] with confirm: true"), "{full}");
        // After fill_form: all of it, empty fields too.
        let filled = held_send_text(&held("textbox “Team”: Rust\ntextbox “Email”: "), true);
        assert!(
            filled.contains("What it would send:\ntextbox “Team”: Rust"),
            "{filled}"
        );
    }

    /// A script's result reads as the tools write it: a view as the view tool's lines, a read as its text, a text as
    /// itself (no quotes, no escaped line breaks), a view inside other values written out the same way.
    #[test]
    fn a_scripts_view_and_read_read_as_the_tools_write_them() {
        let view = json!({
            "state": "s:a.1.0",
            "viewport": [1280.0, 800.0, 0.0, 0.0],
            "nodes": [{
                "ref": 7, "role": "button", "name": "Save", "box": [0.0, 0.0, 80.0, 24.0], "ops": ["click"],
                "state": {"enabled": true, "visible": true, "in_viewport": true, "focused": false}
            }],
            "truncated": false
        });
        let shown = script_result_text(&view);
        assert_eq!(
            shown,
            render_tree(&serde_json::from_value(view.clone()).unwrap())
        );
        assert!(shown.contains("[7] button \"Save\""), "{shown}");
        assert!(
            !shown.contains("viewport") && !shown.contains("\"ops\""),
            "{shown}"
        );
        let read = json!({"state": "s:a.1.0", "text": "# Title\n\nFirst line"});
        assert_eq!(script_result_text(&read), "# Title\n\nFirst line");
        assert_eq!(script_result_text(&json!("two\nlines")), "two\nlines");
        let mixed = script_result_text(&json!({"count": 2, "page": view}));
        assert!(mixed.contains("\"count\":2"), "{mixed}");
        assert!(mixed.contains("[7] button"), "{mixed}");
        assert!(!mixed.contains("viewport"), "{mixed}");
        // Not a look: as JSON.
        assert_eq!(
            script_result_text(&json!({"text": "x"})),
            "{\"text\":\"x\"}"
        );
        assert_eq!(script_result_text(&json!([1, 2])), "[1,2]");
        assert_eq!(
            script_result_text(&json!(["p1.2", "two\nlines"])),
            "— 1 of 2 —\np1.2\n\n— 2 of 2 —\ntwo\nlines"
        );
    }

    #[test]
    fn tool_schemas_are_objects() {
        for t in tools() {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(t["inputSchema"].get("$defs").is_none(), "{}", t["name"]);
        }
        let click = tools().into_iter().find(|t| t["name"] == "click").unwrap();
        assert!(click["inputSchema"]["properties"].get("ref").is_some());
    }

    #[test]
    fn tool_definitions_have_no_cdp_vocabulary() {
        let text = serde_json::to_string(&tools()).unwrap();
        for w in [
            "CDP",
            "DevTools",
            "devtools",
            "Inspector",
            "inspector",
            "Runtime.",
            "DOM.",
            "Target.",
            "Page.",
        ] {
            assert!(!text.contains(w), "`{w}` in the MCP tool definitions");
        }
    }

    #[test]
    fn initialize_negotiates_version() {
        assert_eq!(
            initialize(
                &json!({"protocolVersion": "2024-11-05"}),
                &ToolGroups::default()
            )["protocolVersion"],
            "2024-11-05"
        );
        assert_eq!(
            initialize(
                &json!({"protocolVersion": "1999-01-01"}),
                &ToolGroups::default()
            )["protocolVersion"],
            MCP_VERSIONS[0]
        );
    }

    #[test]
    fn an_oversized_mcp_line_stops_at_the_transport_limit() {
        let client = Client::new(std::path::PathBuf::from("/nonexistent/pw.sock"), "test");
        let mut input = std::io::Cursor::new(vec![b' '; 17 << 20]);
        let error = serve(&mut input, std::io::sink(), client).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(input.position(), (16 << 20) + 1);
    }

    #[test]
    fn a_call_with_half_of_a_character_is_answered_by_its_id() {
        // A client's `text.slice(0, 280)` can end in the middle of an emoji. Answered without an id, it waits for good.
        let client = Client::new(std::path::PathBuf::from("/nonexistent/pw.sock"), "t");
        let input = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"type","arguments":{"page":"p1.1","ref":3,"text":"Thanks \ud83d"}}}"#;
        let mut out = Vec::new();
        serve(format!("{input}\n").as_bytes(), &mut out, client).unwrap();
        let reply: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(reply["id"], 7, "{reply}");
    }

    #[test]
    fn unreachable_browser_is_a_tool_error_not_a_crash() {
        let client = Client::new(std::path::PathBuf::from("/nonexistent/pw.sock"), "t");
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_pages","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#,
            "\n"
        );
        let mut out = Vec::new();
        serve(input.as_bytes(), &mut out, client).unwrap();
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 3, "notifications get no reply");
        // Tool calls run in parallel: answers come as they end, matched by id.
        let reply = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(reply(2)["result"]["isError"], true);
        assert!(
            reply(2)["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Allow Agent Control")
        );
        assert_eq!(reply(3)["error"]["code"], -32601);
    }

    #[test]
    fn tree_renders_compactly() {
        let tree: m::TreeViewResult = serde_json::from_value(json!({
            "state": "s:1", "truncated": true, "headings": ["Find"],
            "nodes": [{"ref": 6, "role": "combobox", "name": "Search", "value": "", "box": [0,0,1,1],
                       "ops": ["click", "fill"], "state": {"enabled": true, "visible": true, "in_viewport": true,
                       "focused": true, "obscured": false}, "heading": 0, "form": "search", "region": "header"},
                      {"ref": 7, "role": "button", "name": "Go", "box": [0,0,1,1], "ops": ["click"],
                       "state": {"enabled": true, "visible": true, "in_viewport": true, "focused": false},
                       "heading": 0, "description": "Runs the search"},
                      {"ref": 8, "role": "tab", "name": "All", "box": [0,0,1,1], "ops": ["click"], "state": {"enabled": true,
                       "visible": true, "in_viewport": true, "focused": true, "aria": ["selected", "expanded"]}}]
        }))
        .unwrap();
        let text = render_tree(&tree);
        let want =
            "## Find\n[6] combobox \"Search\" (focused, editable) · form \"search\" · header\n[7]";
        assert!(text.contains(want), "{text}");
        assert!(
            text.contains(r#"[7] button "Go" — "Runs the search""#),
            "{text}"
        );
        assert!(
            text.contains(r#"[8] tab "All" (focused, selected, expanded)"#),
            "{text}"
        );
        assert_eq!(text.matches("## Find").count(), 1);
        assert!(text.ends_with("view with find (words, or a heading) gives the ones you need"));
        assert!(!text.contains("screen —"), "all on screen: no groups");
    }

    /// An item that holds one link and says nothing else (a list of links, one per item) leaves out its line and the
    /// link's "in"; an item with two elements, or one with its own words, keeps both.
    #[test]
    fn lone_items_say_nothing() {
        let n = |r: u32, role: &str, name: &str, within: Option<u32>| {
            let mut v = json!({"ref": r, "role": role, "name": name, "box": [0, 0, 1, 1], "ops": [],
                "state": {"enabled": true, "visible": true, "in_viewport": true, "focused": false}});
            if role != "listitem" {
                v["ops"] = json!(["click"]);
            }
            if let Some(w) = within {
                v["within"] = json!(w);
            }
            v
        };
        let tree: m::TreeViewResult = serde_json::from_value(json!({
            "state": "s:1", "truncated": false, "headings": [],
            "nodes": [n(1, "listitem", "", None), n(2, "link", "Alone", Some(1)),
                      n(3, "listitem", "", None), n(4, "link", "Open", Some(3)), n(5, "button", "Delete", Some(3)),
                      n(6, "listitem", "Price 4 EUR", None), n(7, "link", "Book", Some(6))]
        }))
        .unwrap();
        let text = render_tree(&tree);
        assert!(
            text.contains("s:1\n[2] link \"Alone\"\n[3] listitem\n"),
            "{text}"
        );
        assert!(text.contains("[5] button \"Delete\" · in [3]"), "{text}");
        assert!(
            text.contains("[6] listitem \"Price 4 EUR\"\n[7] link \"Book\" · in [6]"),
            "{text}"
        );
    }

    /// A drop-down list shows its choices (and how many when cut), so it is set without being opened.
    #[test]
    fn a_list_shows_its_options() {
        let tree: m::TreeViewResult = serde_json::from_value(json!({
            "state": "s:1", "truncated": false, "headings": [],
            "nodes": [{"ref": 4, "role": "combobox", "name": "Version", "value": "2.1", "box": [0, 0, 1, 1],
                "ops": ["select"], "state": {"enabled": true, "visible": true, "in_viewport": true, "focused": false},
                "options": ["2.1", "2.0"], "option_count": 12}]
        }))
        .unwrap();
        let text = render_tree(&tree);
        assert!(
            text.contains(
                "[4] combobox \"Version\" value=\"2.1\" options \"2.1\", \"2.0\", … (12 in all)"
            ),
            "{text}"
        );
    }

    /// `then` takes words after `read` / `view`: what to show and what to look for.
    #[test]
    fn then_carries_find_words() {
        assert_eq!(split_then("read"), ("read", None));
        assert_eq!(split_then(" read  Version 2 "), ("read", Some("Version 2")));
        assert_eq!(split_then("view cli"), ("view", Some("cli")));
        assert!(check_then(Some("read Version")).is_ok());
        assert!(check_then(Some("none of it")).is_err());
        assert!(check_then(Some("look")).is_err());
    }

    /// A workflow's result as asked for: only the named fields of its items, lists cut to `limit` with the rest
    /// counted; objects without any of the fields (a wrapper) keep their lists.
    #[test]
    fn a_workflow_result_keeps_the_asked_fields() {
        let v = json!({"user": "a", "posts": [
            {"title": "One", "url": "/1", "body": "long"},
            {"title": "Two", "url": "/2", "body": "long"},
            {"title": "Three", "url": "/3", "body": "long"}]});
        let fields = vec!["title".to_string(), "url".to_string()];
        let out = select_fields(v, Some(&fields), Some(2));
        assert_eq!(
            out,
            json!({"user": "a", "posts": [{"title": "One", "url": "/1"}, {"title": "Two", "url": "/2"}, "… 1 more"]})
        );
    }

    /// A list cut in the middle by the budget (its columns: the next one's top on screen, the first one's lower
    /// items below) says so where the hole is, not only at the end.
    #[test]
    fn a_hole_in_a_view_is_marked_where_it_is() {
        let link = |r: u32, name: &str| {
            json!({"ref": r, "role": "link", "name": name, "box": [0, 0, 1, 1], "ops": ["click"],
                   "state": {"enabled": true, "visible": true, "in_viewport": true, "focused": false}})
        };
        let tree: m::TreeViewResult = serde_json::from_value(json!({
            "state": "s:1", "truncated": true, "headings": [],
            "nodes": [link(1, "First"), link(2, "Second"), link(9, "Ninth")],
            "gaps": [{"before": 9, "left_out": 6}]
        }))
        .unwrap();
        let text = render_tree(&tree);
        assert!(
            text.contains("[2] link \"Second\"\n… 6 more here\n[9]"),
            "{text}"
        );
    }

    /// A group turned on mid-task adds its tools at the end: what the list was stays its start (only the last
    /// entry, `more_tools` and its list of what is off, changes), so a provider's cache of it holds.
    #[test]
    fn a_group_coming_on_keeps_the_list_start() {
        let names = |g: &ToolGroups| -> Vec<String> {
            tools_in(g)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let mut g = ToolGroups::default();
        let before = names(&g);
        assert_eq!(before.last().map(String::as_str), Some(MORE_TOOLS));
        assert!(g.add("research") && !g.add("research"));
        let after = names(&g);
        assert_eq!(after[..before.len() - 1], before[..before.len() - 1]);
        assert!(after.contains(&"read_pages".to_string()));
        assert_eq!(after.last().map(String::as_str), Some(MORE_TOOLS));
    }

    /// The same details in fewer characters: where elements are as group lines, not a flag per line; a description
    /// repeated word for word as a key; one the name already says left out; text fields' editability implied.
    #[test]
    fn tree_groups_and_shortens() {
        let node = |r: u32, role: &str, name: &str, y: f64, on: bool, extra: Value| {
            let mut n = json!({"ref": r, "role": role, "name": name, "box": [0, y, 10, 10], "ops": ["click"],
                "state": {"enabled": true, "visible": true, "in_viewport": on, "focused": false}});
            for (k, v) in extra.as_object().unwrap() {
                n[k] = v.clone();
            }
            n
        };
        let ext = json!({"description": "External link (opens in new tab)"});
        let tree: m::TreeViewResult = serde_json::from_value(json!({
            "state": "s:1", "truncated": false, "headings": [],
            "nodes": [
                node(1, "link", "Top", -500.0, false, json!({})),
                node(2, "textbox", "Name", 10.0, true, json!({"value": "", "ops": ["click", "fill"]})),
                node(3, "textbox", "Code", 20.0, true, json!({"value": "x1"})),
                node(4, "link", "A", 900.0, false, ext.clone()),
                node(5, "link", "B", 950.0, false, ext.clone()),
                node(6, "link", "C", 990.0, false, ext),
                node(7, "link", ".github, (Directory)", 999.0, false, json!({"description": ".github"})),
                node(8, "listitem", "Item\n x", 1000.0, false, json!({"ops": []})),
                node(9, "link", "Item", 1000.0, false, json!({"within": 8})),
                node(10, "button", "x", 1000.0, false, json!({"within": 8})),
                node(11, "listitem", "Other", 1010.0, false, json!({"ops": []})),
                node(12, "link", "Different", 1010.0, false, json!({"within": 11})),
            ]
        }))
        .unwrap();
        let text = render_tree(&tree);
        assert!(
            text.contains("descriptions: d1 = \"External link (opens in new tab)\""),
            "{text}"
        );
        assert!(
            text.contains("— above the screen —\n[1] link \"Top\"\n— on screen —"),
            "{text}"
        );
        assert!(
            text.contains("[2] textbox \"Name\"\n"),
            "empty and editable: {text}"
        );
        assert!(
            text.contains("[3] textbox \"Code\" value=\"x1\" (read-only)"),
            "{text}"
        );
        assert!(
            text.contains("— below the screen —\n[4] link \"A\" — d1\n"),
            "{text}"
        );
        assert!(
            text.contains("[7] link \".github, (Directory)\"\n") || text.ends_with("(Directory)\""),
            "{text}"
        );
        assert!(!text.contains("offscreen"), "{text}");
        // An item named only by what is in it leaves the name to those lines; any other keeps it.
        assert!(
            text.contains("[8] listitem\n[9] link \"Item\" · in [8]"),
            "{text}"
        );
        assert!(text.contains("[11] listitem \"Other\"\n"), "{text}");
    }

    #[test]
    fn schemas_carry_no_generator_noise() {
        #[derive(Deserialize, JsonSchema)]
        #[allow(dead_code)]
        struct Probe {
            /// How to show it.
            #[serde(default)]
            format: Option<String>,
            /// How many.
            #[serde(default)]
            count: Option<u32>,
            #[serde(default)]
            on: bool,
            #[serde(default)]
            names: Vec<String>,
            #[serde(flatten)]
            target: TargetArgs,
        }
        let s = schema_of::<Probe>();
        let text = s.to_string();
        assert!(s.get("description").is_none(), "{text}");
        assert!(
            !text.contains("uint32") && !text.contains("\"minimum\""),
            "{text}"
        );
        assert!(!text.contains("\"default\""), "{text}");
        // A field named like a keyword stays, with its own schema.
        assert_eq!(
            s["properties"]["format"]["description"], "How to show it.",
            "{text}"
        );
        // An optional field without its `null`: leaving it out says the same.
        assert_eq!(s["properties"]["count"]["type"], json!("integer"), "{text}");
        assert!(!text.contains("\"null\""), "{text}");
        assert!(s["properties"]["ref"].is_object(), "{text}");
    }

    #[test]
    fn speculative_workflows_exist_only_when_the_server_was_started_with_them() {
        let names = |g: &ToolGroups| -> Vec<String> {
            tools_in(g)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let has = |list: &[String], n: &str| list.iter().any(|x| x == n);
        // Without: not listed, not named anywhere a model reads, not reachable through groups.
        let plain = names(&ToolGroups::default());
        assert!(
            !has(&plain, "spawn_workflow") && !has(&plain, "background_run"),
            "{plain:?}"
        );
        assert!(has(&plain, "read_pages"), "read_pages is a core tool");
        // `find` words that differ only in case are one search.
        let words = OneOrMany::Many(vec![
            "Born".into(),
            "born".into(),
            " ".into(),
            "Died".into(),
        ]);
        assert_eq!(words.words(), ["Born", "Died"]);
        let page = |unique: &str| {
            Some(Ok(format!(
                "Books to Scrape\n\n# {unique}\n| Tax | £0.00 |\nFooter text"
            )))
        };
        let mut texts = vec![
            page("One"),
            page("Two"),
            Some(Err(RpcError::new(pw_protocol::ErrorKind::Timeout, "x"))),
            page("Three"),
        ];
        shared_lines_once(&mut texts);
        let text = |i: usize| texts[i].as_ref().unwrap().as_ref().unwrap().clone();
        assert!(
            text(0).contains("Books to Scrape") && text(0).contains("Footer text"),
            "the first keeps them"
        );
        assert_eq!(
            text(1),
            "(3 lines the first page shows too are left out)\n\n# Two"
        );
        assert_eq!(
            text(3),
            "(3 lines the first page shows too are left out)\n\n# Three"
        );
        let all = names(&ToolGroups::parse("all").unwrap());
        assert!(
            !has(&all, "spawn_workflow"),
            "`--tools all` doesn't bring them"
        );
        assert!(ToolGroups::parse("core,speculative").is_err());
        let mut g = ToolGroups::default();
        let (r, came) = more_tools(&mut g, &json!({"enable": ["speculative"]}));
        assert!(came.is_empty() && r["isError"] == true, "{r}");
        for groups in [ToolGroups::default(), ToolGroups::parse("all").unwrap()] {
            let text = serde_json::to_string(&tools_in(&groups)).unwrap();
            assert!(
                !text.contains("spawn_workflow") && !text.contains("background_run"),
                "{text}"
            );
        }
        for groups in [ToolGroups::default(), ToolGroups::code()] {
            assert!(!instructions(&groups).contains("spawn_workflow"));
            assert!(instructions(&groups.with_speculative()).contains("spawn_workflow"));
        }
        // With: listed from the start, right after the core tools (a list that changes later costs the conversation).
        let on = names(&ToolGroups::default().with_speculative());
        let at = |n: &str| on.iter().position(|x| x == n).unwrap();
        assert!(
            at("read_pages") < at("spawn_workflow") && at("spawn_workflow") < at("background_run")
        );
        assert_eq!(on.last().map(String::as_str), Some(MORE_TOOLS));
        assert_eq!(on.len(), plain.len() + 2);
    }

    #[test]
    fn every_tool_is_in_one_group() {
        for t in TOOLS {
            let n = GROUPS
                .iter()
                .filter(|(_, _, tools)| tools.contains(&t.name))
                .count()
                + usize::from(SPECULATIVE_TOOLS.contains(&t.name));
            assert_eq!(n, 1, "{} is in {n} groups", t.name);
        }
        let listed: usize = GROUPS
            .iter()
            .map(|(_, _, tools)| tools.len())
            .sum::<usize>()
            + SPECULATIVE_TOOLS.len();
        assert_eq!(
            listed,
            TOOLS.len(),
            "a group names a tool that doesn't exist"
        );
    }

    /// What a client is told up front names tools that it is given; the others are named with the group that has them.
    #[test]
    fn the_instructions_name_tools_that_are_there() {
        for groups in [
            ToolGroups::code(),
            ToolGroups::default(),
            ToolGroups::code().with_speculative(),
            ToolGroups::default().with_speculative(),
        ] {
            let said = initialize(&json!({}), &groups)["instructions"]
                .as_str()
                .unwrap()
                .to_string();
            let listed = groups.listed();
            let (work, beyond) = said.split_once("by group").expect("the groups' line");
            // A tool named: its name as a word (`page.navigate` is a script's own).
            let names = |text: &str, tool: &str| {
                text.match_indices(tool).any(|(at, _)| {
                    let word = |c: char| c.is_alphanumeric() || c == '_';
                    !text[..at].ends_with(|c| word(c) || c == '.')
                        && !text[at + tool.len()..].starts_with(word)
                })
            };
            for tool in TOOLS {
                assert!(
                    listed.contains(&tool.name) || !names(work, tool.name),
                    "{groups:?}: {} isn't listed: {work}",
                    tool.name
                );
            }
            assert!(names(
                work,
                if groups.0[0] == "code" {
                    "run_script"
                } else {
                    "click"
                }
            ));
            // Each group that is off is there, but those that a page brings by themselves; what its words name is its own.
            for (name, _, adds) in groups.off() {
                let at = beyond.find(&format!("{name} "));
                let told = &beyond[at.unwrap_or_else(|| panic!("{groups:?}: {name}: {beyond}"))..];
                let told = &told[..told.find(')').unwrap()];
                for tool in TOOLS.iter().filter(|t| t.name.contains('_')) {
                    assert!(
                        adds.contains(&tool.name) || !names(told, tool.name),
                        "{groups:?}: {} isn't one of {name}'s: {told}",
                        tool.name
                    );
                }
            }
        }
    }

    /// A tool's name given to a script's `browser.call` gets the method it stands for, or the word that it isn't for
    /// scripts: every tool is one or the other, and the methods exist.
    #[test]
    fn a_script_told_a_tools_name_knows_what_it_means() {
        const PRELUDE: &str = include_str!("../../pw-script/src/prelude.js");
        let between = |from: &str, to: &str| {
            let rest = PRELUDE.split_once(from).expect(from).1;
            rest.split_once(to).expect(to).0.to_string()
        };
        let methods: Vec<(String, String)> = between("const TOOL_METHODS = {", "};")
            .split(',')
            .filter_map(|pair| pair.split_once(':'))
            .map(|(tool, method)| (tool.trim().into(), method.trim().trim_matches('\'').into()))
            .collect();
        let alone = between("const TOOLS_ALONE = [", "];");
        let fields = pw_protocol::schema::method_fields();
        for (tool, method) in &methods {
            assert!(TOOLS.iter().any(|t| t.name == tool), "no tool {tool}");
            assert!(fields.contains_key(method.as_str()), "no method {method}");
        }
        for t in TOOLS {
            let means = methods.iter().any(|(tool, _)| tool == t.name);
            let alone = alone.contains(&format!("'{}'", t.name));
            assert!(means != alone, "{}", t.name);
        }
    }

    #[test]
    fn groups_turn_on_and_say_what_came() {
        let mut g = ToolGroups::default();
        let names = |g: &ToolGroups| -> Vec<String> {
            tools_in(g)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let start = names(&g);
        assert!(start.contains(&"click".to_string()) && start.contains(&MORE_TOOLS.to_string()));
        assert!(!start.contains(&"run_workflow".to_string()));
        let (r, came) = more_tools(&mut g, &json!({"enable": ["workflows"]}));
        assert!(
            came[..].concat().starts_with("workflows: workflows, "),
            "{came:?} {r}"
        );
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("run_workflow"),
            "{r}"
        );
        assert!(names(&g).contains(&"run_workflow".to_string()));
        // Asked for again, the tools are named again: the client may still show the list it began with.
        let (r, came) = more_tools(&mut g, &json!({"enable": ["workflows"]}));
        let said = r["content"][0]["text"].as_str().unwrap();
        assert!(
            came.is_empty() && said.starts_with("on already: workflows. "),
            "{said}"
        );
        assert!(said.contains("\nrun_workflow {name, "), "{said}");
        let (r, came) = more_tools(&mut g, &json!({"enable": ["core"]}));
        let said = r["content"][0]["text"].as_str().unwrap();
        assert!(
            came.is_empty() && said.starts_with("nothing new turned on"),
            "{said}"
        );
        // A group that isn't there is said; the one before it came on, and the client hears of its list.
        let (r, came) = more_tools(&mut g, &json!({"enable": ["notes", "nope"]}));
        assert_eq!((&r["isError"], came.len()), (&json!(true), 1), "{r}");
        let all = ToolGroups::parse("all").unwrap();
        assert!(!names(&all).contains(&MORE_TOOLS.to_string()));
        // Every tool but the two that only come with speculative workflows.
        assert_eq!(names(&all).len(), TOOLS.len() - SPECULATIVE_TOOLS.len());
        assert_eq!(names(&all.with_speculative()).len(), TOOLS.len());
        assert!(ToolGroups::parse("core,network").is_ok() && ToolGroups::parse("core,x").is_err());
        // Code mode: its own few tools instead of core's, and `more_tools` for the rest.
        let code = ToolGroups::parse("code").unwrap();
        assert_eq!(names(&ToolGroups::code()), names(&code));
        assert_eq!(
            names(&ToolGroups::parse("core").unwrap()),
            names(&ToolGroups::default())
        );
        let names: Vec<String> = tools_in(&code)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "open_page",
                "list_pages",
                "close_page",
                "run_script",
                "view",
                "read",
                "more_tools"
            ]
        );
        // There, a group is what it adds: the script group's one tool is listed already, and some of core's are.
        let mut g = ToolGroups::code();
        let said = more_tools_definition(&g)["description"].to_string();
        assert!(
            !said.contains("script (") && said.contains("core (a tool for each single step"),
            "{said}"
        );
        let (r, came) = more_tools(&mut g, &json!({"enable": ["script"]}));
        let said = r["content"][0]["text"].as_str().unwrap().to_string();
        assert!(
            came.is_empty() && said.starts_with("nothing new turned on. Off: core ("),
            "{said}"
        );
        assert!(
            !said.contains("run_script)") && !said.contains("script: run_script"),
            "{said}"
        );
        let (r, came) = more_tools(&mut g, &json!({"enable": ["core"]}));
        let said = r["content"][0]["text"].as_str().unwrap();
        assert!(
            came.len() == 1 && said.starts_with("on now: core. "),
            "{said}"
        );
        assert!(said.contains(NOT_LISTED), "{said}");
        assert!(
            said.contains("\nclick {page, ") && !said.contains("\nopen_page"),
            "{said}"
        );
    }

    /// A tool in one line has all its arguments, and little of its description.
    #[test]
    fn each_tool_fits_in_a_line() {
        let line = |name: &str| in_a_line(TOOLS.iter().find(|t| t.name == name).unwrap());
        assert_eq!(
            line("close_page"),
            "close_page {page}: Close one of your tabs"
        );
        assert_eq!(line("list_pages"), "list_pages {}: List your open tabs");
        assert!(
            line("wait_for").starts_with("wait_for {page, "),
            "{}",
            line("wait_for")
        );
        for t in TOOLS {
            let (line, schema) = (in_a_line(t), (t.schema)());
            assert!(!line.contains('\n'), "{line}");
            for name in schema["properties"]
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys())
            {
                assert!(line.contains(name.as_str()), "{name}: {line}");
            }
            let says = line.split_once("}: ").unwrap().1;
            assert!((15..=160).contains(&says.len()), "{} {line}", says.len());
        }
    }

    /// A call to pass on is a tool call like any other; without one, `more_tools` only turns groups on.
    #[test]
    fn more_tools_passes_a_call_on() {
        assert_eq!(
            to_pass_on(&json!({"call": "click", "arguments": {"page": "p1.1", "ref": 3}})),
            Some(json!({"name": "click", "arguments": {"page": "p1.1", "ref": 3}}))
        );
        assert_eq!(
            to_pass_on(&json!({"call": "list_pages"})),
            Some(json!({"name": "list_pages", "arguments": {}}))
        );
        assert_eq!(to_pass_on(&json!({"enable": ["core"]})), None);
        assert_eq!(to_pass_on(&Value::Null), None);
        // What is wrong with the call is told with what the tool takes, or which tools there are. (No browser is
        // reached: neither call gets that far.)
        let mut client = Client::new(std::path::PathBuf::from("/nonexistent/socket"), "t");
        let mut said = |call: Value| {
            let r = call_passed_on(&mut client, &to_pass_on(&call).unwrap());
            assert_eq!(r["isError"], true, "{r}");
            r["content"][0]["text"].as_str().unwrap().to_string()
        };
        let no_target = said(json!({"call": "click", "arguments": {"page": "p1.1"}}));
        assert!(
            no_target.contains("give `ref` or `selector`\nclick takes: {")
                && no_target.contains("CSS selector, when no ref fits"),
            "{no_target}"
        );
        let no_page = said(json!({"call": "scroll"}));
        assert!(
            no_page.contains("missing field `page`\nscroll takes: {"),
            "{no_page}"
        );
        let none = said(json!({"call": "clik"}));
        assert!(
            none.contains("unknown tool `clik`\nthere are: open_page, "),
            "{none}"
        );
        assert!(!none.contains("spawn_workflow"), "{none}");
        assert!(said(json!({"call": MORE_TOOLS})).contains("unknown tool `more_tools`"));
        assert!(!said(json!({"call": "spawn_workflow"})).contains(" takes: "));
    }

    /// The skill (`.agents/skills/purowser/SKILL.md`) names only tools that exist, with arguments they take: a tool
    /// or an argument renamed here must be renamed there. What it writes in backticks as a bare word, or as a word
    /// and `{arguments}`, is read as a tool; the few bare words that aren't tools are listed.
    #[test]
    fn the_skill_names_tools_and_arguments_that_exist() {
        const SKILL: &str = include_str!("../../../.agents/skills/purowser/SKILL.md");
        // An argument's name (`find`), a script's function (`result`) and the example's tags.
        const NOT_TOOLS: &[&str] = &["find", "result", "art", "artist"];
        let schema = |name: &str| -> Option<Value> {
            if name == MORE_TOOLS {
                return Some(schema_of::<MoreToolsArgs>());
            }
            TOOLS.iter().find(|t| t.name == name).map(|t| (t.schema)())
        };
        let (mut tools, mut arguments) = (0, 0);
        for (i, span) in SKILL.split('`').enumerate() {
            // Odd pieces are inside backticks.
            if i % 2 == 0 {
                continue;
            }
            let word: String = span
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                .collect();
            let rest = &span[word.len()..];
            if word.is_empty() || !(rest.is_empty() || rest.starts_with(" {")) {
                continue;
            }
            // A prefixed name is the tool after its prefix.
            let name = word.rsplit("__").next().unwrap_or(&word);
            if NOT_TOOLS.contains(&name) {
                continue;
            }
            let Some(schema) = schema(name) else {
                panic!("the skill names `{span}`: no tool `{name}`");
            };
            tools += 1;
            let Some(inside) = rest.strip_prefix(" {").and_then(|r| r.strip_suffix('}')) else {
                continue;
            };
            // `{url, then: "read <words>"}`: each argument is the word before a colon or a comma, outside quotes
            // and brackets.
            let (mut depth, mut quoted, mut current, mut names) =
                (0, false, String::new(), Vec::new());
            let mut value = false;
            for c in inside.chars() {
                match c {
                    '"' => quoted = !quoted,
                    '[' | '{' if !quoted => depth += 1,
                    ']' | '}' if !quoted => depth -= 1,
                    ':' if !quoted && depth == 0 => value = true,
                    ',' if !quoted && depth == 0 => {
                        names.push(std::mem::take(&mut current));
                        value = false;
                    }
                    c if !quoted && depth == 0 && !value => current.push(c),
                    _ => {}
                }
            }
            names.push(current);
            for argument in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                assert!(
                    schema["properties"].get(argument).is_some(),
                    "the skill writes `{span}`: `{name}` takes no `{argument}`"
                );
                arguments += 1;
            }
        }
        assert!(
            tools >= 30 && arguments >= 10,
            "{tools} tools, {arguments} arguments read"
        );
    }

    #[test]
    fn groups_come_on_from_what_calls_showed() {
        // No browser: the workflow lookup fails quietly and lists nothing.
        let mut client = Client::new(
            crate::client::Endpoint::Socket("/nonexistent/purowser.sock".into()),
            "test",
        );
        let groups = Mutex::new(ToolGroups::default());
        let seen = Mutex::new(Seen::default());
        let (on, notes) = turn_on_for(&mut client, vec![Hint::Forbidden], &groups, &seen);
        assert_eq!(on, ["tabs"]);
        assert!(notes[0].contains("request_access"), "{notes:?}");
        let (on, notes) = turn_on_for(
            &mut client,
            vec![Hint::Opened("https://example.com/".into())],
            &groups,
            &seen,
        );
        assert!(on.is_empty() && notes.is_empty(), "{notes:?}");
        // Without speculative workflows, a second page of one kind says nothing.
        let opened = |u: &str| vec![Hint::Opened(u.to_string())];
        for i in 1..=2 {
            let (on, notes) = turn_on_for(
                &mut client,
                opened(&format!("https://plain.test/item/{i}")),
                &groups,
                &seen,
            );
            assert!(on.is_empty() && notes.is_empty(), "{notes:?}");
        }
        // With them, it suggests a background run, once. Its tools are listed from the start: nothing comes on (a
        // tool list that changes in the middle of a task costs the whole conversation again).
        let mut client = Client::new(
            crate::client::Endpoint::Socket("/nonexistent/purowser.sock".into()),
            "test",
        )
        .with_feature(pw_protocol::features::SPECULATIVE_WORKFLOWS);
        let (_, notes) = turn_on_for(
            &mut client,
            opened("https://shop.test/item/1"),
            &groups,
            &seen,
        );
        assert!(notes.is_empty(), "{notes:?}");
        let (on, notes) = turn_on_for(
            &mut client,
            opened("https://shop.test/item/2"),
            &groups,
            &seen,
        );
        assert!(on.is_empty(), "{on:?}");
        assert!(
            notes[0].contains("https://shop.test/item/{…}") && notes[0].contains("spawn_workflow"),
            "{notes:?}"
        );
        let (_, notes) = turn_on_for(
            &mut client,
            opened("https://shop.test/item/3"),
            &groups,
            &seen,
        );
        assert!(notes.is_empty(), "once: {notes:?}");
    }

    #[test]
    fn a_drafts_labels_never_send_a_call_back() {
        let mut spec = json!({"name": "mystery stock", "params": ["url"], "steps": []});
        let m = spec.as_object_mut().unwrap();
        draft_labels(
            m,
            Some("https://books.toscrape.com:443/catalogue/x_1/index.html"),
        );
        assert_eq!(m["name"], "mystery-stock");
        assert_eq!(m["scope"], json!({"origin": "books.toscrape.com"}));
        let mut bare = json!({"steps": [], "scope": {"origin": "a.test"}});
        let m = bare.as_object_mut().unwrap();
        draft_labels(m, None);
        assert_eq!(m["name"], "draft");
        assert_eq!(
            m["scope"],
            json!({"origin": "a.test"}),
            "a given scope stays"
        );
    }

    #[test]
    fn a_page_says_what_the_site_refused() {
        let page = |status, retry_after_s, refused| m::PageInfo {
            page: pw_protocol::types::PageId("p1".into()),
            owner: pw_protocol::types::Owner::Human,
            url: "https://example.com/".into(),
            title: "Example".into(),
            loading: false,
            readiness: None,
            reused: false,
            asleep: false,
            status,
            retry_after_s,
            refused,
        };
        assert_eq!(refused_note(&page(Some(200), None, None)), "");
        assert_eq!(refused_note(&page(None, None, None)), "");
        assert_eq!(
            refused_note(&page(Some(429), Some(5), None)),
            " (the site refused this page: 429, it asks to wait 5 s; slow down before asking again)"
        );
        assert_eq!(
            refused_note(&page(Some(503), None, Some(2))),
            " (the site refused this page: 503; slow down before asking again)"
        );
        assert_eq!(
            refused_note(&page(Some(200), None, Some(1))),
            " (the site refused 1 of this page's own data request: what it shows may be missing; slow down, then \
             reload)"
        );
        assert!(
            refused_note(&page(Some(200), None, Some(3)))
                .contains("3 of this page's own data requests")
        );
        assert!(page_line(&page(Some(200), None, Some(1))).contains("refused 1"));
    }

    #[test]
    fn a_load_says_what_it_did_not_wait_for() {
        let ready = |in_flight| m::Readiness {
            ready: true,
            ms: 510,
            waiting_for: None,
            in_flight,
            downloaded: None,
        };
        assert_eq!(readiness_note(Some(&ready(None))), "");
        assert_eq!(readiness_note(None), "");
        assert_eq!(
            readiness_note(Some(&ready(Some(1)))),
            " (1 data request of this site still in flight: more may arrive)"
        );
        assert_eq!(
            readiness_note(Some(&ready(Some(3)))),
            " (3 data requests of this site still in flight: more may arrive)"
        );
        let waiting = m::Readiness {
            ready: false,
            ms: 5000,
            waiting_for: Some("2 data requests of the page still in flight".into()),
            in_flight: None,
            downloaded: None,
        };
        assert_eq!(
            readiness_note(Some(&waiting)),
            " (not ready after 5000 ms: still waiting for 2 data requests of the page still in flight)"
        );
    }

    #[test]
    fn a_scripts_failing_statement_is_found_in_a_line_of_many() {
        let source = "const p = 1; await p.click('149'); result(2);\n  await p.fill(3, 'ş');";
        let at = |line, column| statement_at(source, line, column);
        assert_eq!(at(1, 22).as_deref(), Some("await p.click('149')"));
        assert_eq!(at(1, 1).as_deref(), Some("const p = 1"));
        assert_eq!(at(2, 11).as_deref(), Some("await p.fill(3, 'ş')"));
        assert_eq!((at(3, 1), at(0, 1), at(2, 900)), (None, None, None));
        let long = format!("f({})", "x".repeat(300));
        assert_eq!(statement_at(&long, 1, 1).unwrap().chars().count(), 121);
    }

    #[test]
    fn a_time_is_written_in_utc() {
        let at = |secs| utc(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs));
        assert_eq!(at(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(at(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(at(1_798_761_599), "2026-12-31 23:59:59 UTC");
        assert_eq!(at(1_798_761_600), "2027-01-01 00:00:00 UTC");
    }

    #[test]
    fn big_results_are_cut_to_fit() {
        use pw_protocol::workflow::{BatchItem, BatchState, BatchStatus};
        let status = |text: &str| BatchStatus {
            run: "r".into(),
            state: BatchState::Done,
            total: 20,
            done: 20,
            items: (0..20)
                .map(|index| BatchItem {
                    index,
                    state: BatchState::Done,
                    result: Some(Value::String(text.into())),
                    reason: None,
                    page: None,
                })
                .collect(),
            cursor: 1,
        };
        let small = fit_results(&status("20 e00eb4fd7b871a48"));
        assert!(small.get("note").is_none());
        assert_eq!(small["items"][3]["result"], "20 e00eb4fd7b871a48");
        let page = "Books to Scrape. ".repeat(150);
        let big = fit_results(&status(&page));
        assert!(
            big["note"]
                .as_str()
                .unwrap()
                .contains("only the values you need")
        );
        assert!(
            big.to_string().len() < RESULTS_BUDGET + 4_000,
            "{}",
            big.to_string().len()
        );
        assert!(big["items"][0]["result"].as_str().unwrap().ends_with('…'));
    }

    #[test]
    fn pages_of_one_kind() {
        let t = |a: &str, b: &str| same_shape(a, b);
        assert_eq!(
            t("https://a.test/item/1", "https://a.test/item/2").as_deref(),
            Some("https://a.test/item/{…}")
        );
        assert_eq!(
            t(
                "https://books.test/catalogue/sharp-objects_997/index.html",
                "https://books.test/catalogue/in-a-dark-dark-wood_963/index.html"
            )
            .as_deref(),
            Some("https://books.test/catalogue/{…}/index.html")
        );
        assert_eq!(
            t(
                "https://a.test/view?id=1&lang=en",
                "https://a.test/view?id=2&lang=en"
            )
            .as_deref(),
            Some("https://a.test/view?id={…}&lang=en")
        );
        assert_eq!(
            t("https://a.test/item/1", "https://b.test/item/2"),
            None,
            "another site"
        );
        assert_eq!(
            t("https://a.test/item/1", "https://a.test/item/1"),
            None,
            "the same page"
        );
        assert_eq!(
            t("https://a.test/a/1", "https://a.test/b/2"),
            None,
            "two segments differ"
        );
        assert_eq!(
            t("https://a.test/docs/", "https://a.test/docs/x"),
            None,
            "a page and its directory"
        );
        assert_eq!(t("https://a.test/", "https://a.test/about"), None);
        assert_eq!(
            t("https://a.test/docs/intro", "https://a.test/docs/setup"),
            None,
            "docs pages aren't items"
        );
        assert_eq!(
            t("https://a.test/s?q=cats", "https://a.test/s?q=dogs"),
            None,
            "two searches"
        );
    }

    /// `schema/mcp-tools.json` (every group with its tools, as a model gets them) must match the tools here: the
    /// documentation's page of tools is made from it. Regenerate with `cargo xtask schema`.
    #[test]
    fn committed_tools_are_current() {
        let groups: Vec<Value> = GROUPS
            .iter()
            .map(|(name, about, tools)| {
                let tools: Vec<Value> = tools
                    .iter()
                    .map(|n| definition(TOOLS.iter().find(|t| t.name == *n).unwrap()))
                    .collect();
                json!({ "name": name, "about": about, "tools": tools })
            })
            .collect();
        let fresh = serde_json::to_string_pretty(&json!({ "groups": groups })).unwrap() + "\n";
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../schema/mcp-tools.json");
        if std::env::var_os("PW_UPDATE_SCHEMA").is_some() {
            std::fs::write(&path, &fresh).unwrap();
            return;
        }
        assert!(
            std::fs::read_to_string(&path).unwrap_or_default() == fresh,
            "schema/mcp-tools.json is stale: run `cargo xtask schema`"
        );
    }
}

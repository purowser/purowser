//! Made-up model providers for Paw's tests, under `/assistant/<provider>` of the fixture server: each takes a request at
//! the address and in the shape of the real one, notes what it came with, and streams its answer the way that provider
//! does (the event shapes were taken from the real ones or their documentation). Each can also be given a list of
//! models to tell ([`tells`]); without one, it knows no such address.

use std::collections::{HashMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::fixtures::{assistant_auth, plain};

/// What the made-up providers answer.
pub const ANSWER: &str = "The page sells a kettle, model K-417, for 37 euros.";

/// A request one of them got.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub provider: String,
    /// The request as it was sent (none: it asked for the models).
    pub body: Value,
    pub query: String,
    pub authorization: String,
    pub account: String,
    /// Every header it came with that can hold a credential, by name.
    pub carried: Vec<(String, String)>,
    pub headers: HashMap<String, String>,
    pub body_bytes: usize,
    /// The model it asked for, and its reasoning effort.
    pub model: String,
    pub effort: String,
}

static SEEN: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static LISTED: Mutex<Vec<Request>> = Mutex::new(Vec::new());
/// Tool calls to make, one a request, before an answer: a tool's name and its arguments.
static CALLS: Mutex<VecDeque<(String, Value)>> = Mutex::new(VecDeque::new());
/// What each says when it is asked for its models.
static TOLD: Mutex<Option<HashMap<String, (u16, Value)>>> = Mutex::new(None);

/// The questions they got so far.
pub fn seen() -> Vec<Request> {
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The times one of them was asked for its models.
pub fn list_asked(provider: &str) -> Vec<Request> {
    let all = LISTED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .filter(|r| r.provider == provider)
        .cloned()
        .collect()
}

/// The tool calls they make next, in place of an answer.
pub fn calls(calls: Vec<(&str, Value)>) {
    let mut q = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    q.clear();
    q.extend(calls.into_iter().map(|(n, a)| (n.to_string(), a)));
}

/// What the providers tell of their models while this lives. Then they know no such address again.
pub struct Lists;

impl Lists {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
        Lists
    }

    /// `provider` answers `status` and `body` when it is asked for its models.
    pub fn tells(&self, provider: &str, status: u16, body: Value) {
        let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
        told.get_or_insert_with(HashMap::new)
            .insert(provider.to_string(), (status, body));
    }
}

impl Drop for Lists {
    fn drop(&mut self) {
        *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// One of ChatGPT's models, as it lists them.
pub fn chatgpt_model(slug: &str, name: &str, priority: u32, visibility: &str) -> Value {
    json!({
        "slug": slug, "display_name": name, "priority": priority, "visibility": visibility, "context_window": 272_000,
        "input_modalities": ["text", "image"],
        "supported_reasoning_levels": [{ "effort": "low" }, { "effort": "medium" }, { "effort": "high" }, { "effort": "ultra" }],
    })
}

/// The provider a path is at, and the path as that provider knows it.
pub fn asked(path: &str) -> Option<(&str, &str)> {
    let (provider, at) = path.strip_prefix("/assistant/")?.split_once('/')?;
    ["chatgpt", "openai", "anthropic", "google", "openrouter"]
        .contains(&provider)
        .then_some((provider, at))
}

/// How a provider takes a question and answers it.
enum Kind {
    Responses,
    Completions,
    Messages,
    Gemini,
}

/// Answers a request to one of them ([`asked`]).
pub fn serve(
    (provider, at): (&str, &str),
    query: &str,
    headers: &[(String, String)],
    reader: &mut BufReader<TcpStream>,
    mut stream: TcpStream,
) {
    let header = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let length: usize = header("content-length").parse().unwrap_or(0);
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let mut request = Request {
        provider: provider.to_string(),
        body: asked.clone(),
        query: query.to_string(),
        authorization: header("authorization"),
        account: header("chatgpt-account-id"),
        carried: headers
            .iter()
            .filter(|(k, _)| {
                matches!(
                    k.as_str(),
                    "authorization" | "x-api-key" | "x-goog-api-key" | "cookie"
                )
            })
            .cloned()
            .collect(),
        headers: headers.iter().cloned().collect(),
        body_bytes: length,
        model: asked["model"].as_str().unwrap_or_default().to_string(),
        effort: String::new(),
    };
    let no = |stream: &mut TcpStream, status: u16, what: Value| {
        let _ = stream.write_all(&plain(
            status,
            "application/json",
            what.to_string().as_bytes(),
        ));
    };
    let gemini = at
        .strip_prefix("models/")
        .and_then(|m| m.strip_suffix(":streamGenerateContent"));
    let kind = match (provider, at) {
        ("chatgpt", "codex/models")
        | ("openai" | "anthropic" | "google", "models")
        | ("openrouter", "models/user") => {
            LISTED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(request);
            let told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
            let (status, body) = told
                .as_ref()
                .and_then(|all| all.get(provider).cloned())
                .unwrap_or((404, json!({ "error": { "message": "no such address" } })));
            drop(told);
            return no(&mut stream, status, body);
        }
        ("chatgpt", "codex/responses") | ("openai", "responses") => Kind::Responses,
        ("openrouter", "chat/completions") => Kind::Completions,
        ("anthropic" | "openrouter", "messages") => Kind::Messages,
        ("google", _) if gemini.is_some() => Kind::Gemini,
        _ => return no(&mut stream, 404, json!({ "error": "no such address" })),
    };
    let effort = match kind {
        Kind::Responses | Kind::Completions => &asked["reasoning"]["effort"],
        // For a model that takes one with each message, the last message's.
        Kind::Messages => asked["messages"]
            .as_array()
            .and_then(|all| all.last())
            .map(|last| &last["output_config"]["effort"])
            .filter(|effort| effort.is_string())
            .unwrap_or(&asked["output_config"]["effort"]),
        Kind::Gemini => &asked["generationConfig"]["thinkingConfig"]["thinkingLevel"],
    };
    request.effort = effort.as_str().unwrap_or_default().to_string();
    if let Some(model) = gemini {
        request.model = model.to_string();
    }
    let model = request.model.clone();
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).push(request);
    // What the real ones need: Anthropic a version, and a word for what is in beta; Google the streamed form.
    if matches!(kind, Kind::Messages) {
        let with_beta = asked["messages"]
            .as_array()
            .is_some_and(|all| all.iter().any(|m| m["role"] == "system"));
        let lacks = |name: &str| header(name).is_empty().then(|| name.to_string());
        let lacking = lacks("anthropic-version")
            .or_else(|| with_beta.then(|| lacks("anthropic-beta")).flatten());
        if let Some(name) = lacking {
            let error = json!({ "type": "invalid_request_error", "message": format!("{name}: header is required") });
            return no(&mut stream, 400, json!({ "type": "error", "error": error }));
        }
    }
    if matches!(kind, Kind::Gemini) && query != "alt=sse" {
        return no(&mut stream, 400, json!({ "error": { "message": query } }));
    }
    // A token the provider took back before its time (IT-357): refused.
    let withdrawn = assistant_auth(|a| a.withdrawn.clone());
    if withdrawn.is_some_and(|w| header("authorization").ends_with(&w)) {
        return no(&mut stream, 401, json!({ "error": "token_expired" }));
    }
    let _ = stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
    );
    let _ = stream.flush();
    // A tool call the test queued, in place of the answer (IT-374).
    let call = CALLS.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
    let events = match (kind, call) {
        (Kind::Responses, None) => responses_text(ANSWER),
        (Kind::Responses, Some((name, args))) => responses_call(&name, &args),
        (Kind::Completions, call) => completions(&model, call),
        (Kind::Messages, call) => messages(&model, call),
        (Kind::Gemini, call) => gemini_parts(&model, call),
    };
    for (event, gap) in events {
        if stream.write_all(event.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        std::thread::sleep(std::time::Duration::from_millis(gap));
    }
}

/// A number of its own for each tool call.
fn call_number() -> usize {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// The answer, or a tool call, as OpenRouter streams chat completions.
fn completions(model: &str, call: Option<(String, Value)>) -> Vec<(String, u64)> {
    let chunk = |delta: Value, finish: Option<&str>| {
        let chunk = json!({
            "id": "gen-fixture", "object": "chat.completion.chunk", "created": 1_795_000_000, "model": model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        });
        (format!("data: {chunk}\n\n"), 15)
    };
    let mut events = vec![chunk(json!({ "role": "assistant", "content": "" }), None)];
    if let Some((name, args)) = &call {
        let id = format!("call_{}_{name}", call_number());
        let function = json!({ "name": name, "arguments": args.to_string() });
        events.push(chunk(
            json!({ "tool_calls": [{ "index": 0, "id": id, "type": "function", "function": function }] }),
            None,
        ));
        events.push(chunk(json!({}), Some("tool_calls")));
    } else {
        for word in ANSWER.split_inclusive(' ') {
            events.push(chunk(json!({ "content": word }), None));
        }
        events.push(chunk(json!({}), Some("stop")));
    }
    let usage = json!({ "id": "gen-fixture", "object": "chat.completion.chunk", "choices": [],
        "usage": { "prompt_tokens": 120, "completion_tokens": 14, "total_tokens": 134 } });
    events.push((format!("data: {usage}\n\ndata: [DONE]\n\n"), 0));
    events
}

/// The answer, or a tool call, as Anthropic streams a message.
fn messages(model: &str, call: Option<(String, Value)>) -> Vec<(String, u64)> {
    let event = |kind: &str, mut data: Value| {
        data["type"] = json!(kind);
        (format!("event: {kind}\ndata: {data}\n\n"), 15)
    };
    let mut events = vec![event(
        "message_start",
        json!({ "message": { "id": "msg_fixture", "type": "message", "role": "assistant", "model": model, "content": [],
            "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 21, "output_tokens": 1 } } }),
    )];
    let (block, deltas, stop) = match &call {
        Some((name, args)) => (
            json!({ "type": "tool_use", "id": format!("toolu_{}", call_number()), "name": name, "input": {} }),
            vec![json!({ "type": "input_json_delta", "partial_json": args.to_string() })],
            "tool_use",
        ),
        None => (
            json!({ "type": "text", "text": "" }),
            ANSWER
                .split_inclusive(' ')
                .map(|word| json!({ "type": "text_delta", "text": word }))
                .collect(),
            "end_turn",
        ),
    };
    events.push(event(
        "content_block_start",
        json!({ "index": 0, "content_block": block }),
    ));
    for delta in deltas {
        events.push(event(
            "content_block_delta",
            json!({ "index": 0, "delta": delta }),
        ));
    }
    events.push(event("content_block_stop", json!({ "index": 0 })));
    events.push(event(
        "message_delta",
        json!({ "delta": { "stop_reason": stop, "stop_sequence": null }, "usage": { "output_tokens": 12 } }),
    ));
    events.push(event("message_stop", json!({})));
    events
}

/// The answer, or a tool call, as Google streams one: whole answers so far, part by part.
fn gemini_parts(model: &str, call: Option<(String, Value)>) -> Vec<(String, u64)> {
    let chunk = |part: Value, finish: Option<&str>| {
        let mut candidate = json!({ "content": { "role": "model", "parts": [part] }, "index": 0 });
        if let Some(finish) = finish {
            candidate["finishReason"] = json!(finish);
        }
        let chunk = json!({ "candidates": [candidate], "modelVersion": model, "responseId": "fixture",
            "usageMetadata": { "promptTokenCount": 21, "candidatesTokenCount": 12, "totalTokenCount": 33 } });
        (format!("data: {chunk}\r\n\r\n"), 15)
    };
    if let Some((name, args)) = &call {
        return vec![chunk(
            json!({ "functionCall": { "name": name, "args": args } }),
            Some("STOP"),
        )];
    }
    let mut events: Vec<(String, u64)> = ANSWER
        .split_inclusive(' ')
        .map(|word| chunk(json!({ "text": word }), None))
        .collect();
    events.push(chunk(json!({ "text": "" }), Some("STOP")));
    events
}

/// A tool call as ChatGPT's backend streams one: a function-call item, its arguments, done.
fn responses_call(name: &str, args: &Value) -> Vec<(String, u64)> {
    let n_call = call_number();
    let arguments = args.to_string();
    let item = |status: &str, arguments: &str| {
        json!({ "type": "function_call", "id": format!("fc_fixture_{n_call}"), "call_id": format!("call_{n_call}_{name}"), "name": name,
            "arguments": arguments, "status": status })
    };
    let response = |status: &str, done: bool| {
        json!({ "id": "resp_fixture_call", "object": "response", "status": status, "model": "gpt-6.1-terra",
            "output": if done { vec![item("completed", &arguments)] } else { vec![] },
            "usage": if done { json!({ "input_tokens": 30, "input_tokens_details": { "cached_tokens": 0 },
                "output_tokens": 8, "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 38 }) } else { json!(null) } })
    };
    let mut n = 0;
    let mut event = |kind: &str, mut data: Value| {
        data["type"] = json!(kind);
        data["sequence_number"] = json!(n);
        n += 1;
        (format!("event: {kind}\ndata: {data}\n\n"), 10)
    };
    vec![
        event(
            "response.created",
            json!({ "response": response("in_progress", false) }),
        ),
        event(
            "response.output_item.added",
            json!({ "output_index": 0, "item": item("in_progress", "") }),
        ),
        event(
            "response.function_call_arguments.delta",
            json!({ "item_id": format!("fc_fixture_{n_call}"), "output_index": 0, "delta": arguments }),
        ),
        event(
            "response.function_call_arguments.done",
            json!({ "item_id": format!("fc_fixture_{n_call}"), "output_index": 0, "arguments": arguments }),
        ),
        event(
            "response.output_item.done",
            json!({ "output_index": 0, "item": item("completed", &arguments) }),
        ),
        event(
            "response.completed",
            json!({ "response": response("completed", true) }),
        ),
    ]
}

/// A text answer as ChatGPT's backend streams one: the events, each with the pause after it (ms). The answer comes
/// word by word.
fn responses_text(answer: &str) -> Vec<(String, u64)> {
    let message = |status: &str, text: Option<&str>| {
        json!({ "type": "message", "id": "msg_fixture", "role": "assistant", "status": status,
            "content": text.map_or_else(Vec::new, |t| vec![json!({ "type": "output_text", "text": t, "annotations": [] })]) })
    };
    let response = |status: &str, done: bool| {
        json!({ "id": "resp_fixture", "object": "response", "status": status, "model": "gpt-6.1-terra",
            "output": if done { vec![message("completed", Some(answer))] } else { vec![] },
            "usage": if done { json!({ "input_tokens": 21, "input_tokens_details": { "cached_tokens": 0 },
                "output_tokens": 12, "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 33 }) } else { json!(null) } })
    };
    let mut n = 0;
    let mut event = |kind: &str, mut data: Value, gap: u64| {
        data["type"] = json!(kind);
        data["sequence_number"] = json!(n);
        n += 1;
        (format!("event: {kind}\ndata: {data}\n\n"), gap)
    };
    let mut events = vec![
        event(
            "response.created",
            json!({ "response": response("in_progress", false) }),
            0,
        ),
        event(
            "response.in_progress",
            json!({ "response": response("in_progress", false) }),
            0,
        ),
        event(
            "response.output_item.added",
            json!({ "output_index": 0, "item": message("in_progress", None) }),
            0,
        ),
        event(
            "response.content_part.added",
            json!({ "item_id": "msg_fixture", "output_index": 0, "content_index": 0,
                "part": { "type": "output_text", "text": "", "annotations": [] } }),
            0,
        ),
    ];
    let words: Vec<&str> = answer.split_inclusive(' ').collect();
    for word in words {
        events.push(event(
            "response.output_text.delta",
            json!({ "item_id": "msg_fixture", "output_index": 0, "content_index": 0, "delta": word }),
            60,
        ));
    }
    events.extend([
        event(
            "response.output_text.done",
            json!({ "item_id": "msg_fixture", "output_index": 0, "content_index": 0, "text": answer }),
            0,
        ),
        event(
            "response.content_part.done",
            json!({ "item_id": "msg_fixture", "output_index": 0, "content_index": 0,
                "part": { "type": "output_text", "text": answer, "annotations": [] } }),
            0,
        ),
        event("response.output_item.done", json!({ "output_index": 0, "item": message("completed", Some(answer)) }), 0),
        event("response.completed", json!({ "response": response("completed", true) }), 0),
    ]);
    events
}

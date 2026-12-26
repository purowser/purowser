use std::path::PathBuf;

use purowser_protocol::methods::{self, *};
use purowser_protocol::types::*;
use purowser_protocol::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
    let text = serde_json::to_string(&value).unwrap();
    let back: T = serde_json::from_str(&text).unwrap();
    assert_eq!(back, value, "{text}");
}

fn page() -> PageId {
    PageId("p1".into())
}

#[test]
fn values_round_trip() {
    round_trip(HelloParams {
        protocol: PROTOCOL_VERSION.into(),
        client: Some(ClientInfo {
            name: "cli".into(),
            version: "0.1".into(),
        }),
        token: None,
        features: vec![purowser_protocol::features::SPECULATIVE_WORKFLOWS.into()],
        pace: Some("instant".into()),
    });
    round_trip(PageInfo {
        page: page(),
        owner: Owner::Agent(AgentId("a1".into())),
        url: "https://example.com/".into(),
        title: "Example".into(),
        loading: false,
        readiness: Some(purowser_protocol::methods::Readiness {
            ready: false,
            ms: 15_000,
            waiting_for: Some("the site's ready hook `#feed`".into()),
            in_flight: Some(2),
            downloaded: Some(purowser_protocol::methods::Download {
                path: "/tmp/report.csv".into(),
                done: true,
                bytes: 12,
                error: Some("the connection was lost".into()),
            }),
        }),
        reused: true,
        asleep: true,
        status: Some(503),
        retry_after_s: Some(2),
        refused: Some(1),
    });
    round_trip(purowser_protocol::methods::PageSleepAfterParams {
        page: page(),
        secs: None,
    });
    round_trip(purowser_protocol::methods::PageAwakeResult {
        woke: true,
        state_lost: true,
    });
    round_trip(ActTargetParams {
        page: page(),
        target: Target::Point([1.5, 2.0]),
        confirm: Some("c:0123".into()),
        meta: CallMeta {
            request_id: Some("c-1".into()),
            expect_state: Some(StateToken("s:1".into())),
        },
    });
    round_trip(TreeViewResult {
        state: StateToken("s:2".into()),
        viewport: [800.0, 600.0, 0.0, 0.0],
        headings: vec!["Sign in".into()],
        truncated: true,
        outline: vec!["Request access".into()],
        gaps: vec![purowser_protocol::methods::ViewGap {
            before: NodeRef(9),
            left_out: 4,
        }],
        forms_beyond: vec![purowser_protocol::methods::FormBeyond {
            name: "Request access".into(),
            fields: vec![purowser_protocol::methods::FieldBeyond {
                node: NodeRef(12),
                role: "button".into(),
                name: "Request access".into(),
            }],
        }],
        still_changing: true,
        still_loading: None,
        status: Some(404),
        document: Some("application/pdf".into()),
        notes: vec![],
        delta: None,
        challenge: Some(purowser_protocol::methods::Challenge {
            page: PageId("p1.2".into()),
            kind: "two_factor".into(),
            provider: None,
            evidence: "one-time-code".into(),
            owner: "a1".into(),
            handler: Some("h1".into()),
        }),
        nodes: vec![Node {
            node: NodeRef(1),
            role: "form".into(),
            name: String::new(),
            value: None,
            url: None,
            within: None,
            frame: None,
            state: NodeState {
                enabled: true,
                visible: true,
                ..Default::default()
            },
            bounds: [0.0, 0.0, 100.0, 50.0],
            ops: vec![],
            heading: Some(0),
            form: None,
            region: None,
            description: None,
            notes: vec![],
            options: vec![],
            option_count: None,
            kids: vec![Node {
                node: NodeRef(2),
                role: "textbox".into(),
                name: "Email".into(),
                value: Some("a@b.c".into()),
                url: None,
                within: None,
                frame: None,
                state: NodeState::default(),
                bounds: [1.0, 2.0, 3.0, 4.0],
                ops: vec!["fill".into(), "focus".into()],
                heading: Some(0),
                form: Some("login".into()),
                region: Some("dialog".into()),
                description: Some("Work address".into()),
                notes: vec![],
                options: vec![],
                option_count: None,
                kids: vec![],
                key: Some("id:email".into()),
            }],
            key: None,
        }],
    });
    round_trip(TreeReadResult {
        state: StateToken("s:3".into()),
        text: "# Title".into(),
        blob: Some(BlobRef {
            blob: "b:1".into(),
            bytes: 9000,
            media_type: "text/markdown".into(),
            preview: None,
        }),
        found: None,
        outline: vec!["Attributes".into(), "Methods".into()],
        still_changing: false,
        still_loading: Some("the page itself (the site hasn't answered yet)".into()),
        whole_text: true,
        shows: Some(4500),
        no_text: false,
        document: None,
        status: None,
        dialog: Some("Where to?".into()),
        challenge: None,
    });
    round_trip(TreeReadResult {
        state: StateToken("s:4".into()),
        text: "## Attributes\n\n| `multiple` | `email`, `file` |".into(),
        blob: None,
        found: Some(ReadFound {
            parts: 1,
            partial: true,
            missing: vec!["nowhere".into()],
            whole_text: false,
        }),
        outline: vec![],
        still_changing: true,
        still_loading: None,
        whole_text: false,
        shows: None,
        no_text: true,
        document: Some("image/png".into()),
        status: Some(429),
        dialog: None,
        challenge: None,
    });
    round_trip(Response::ok(Id::Number(1), Empty {}));
    round_trip(Response::err(
        None,
        RpcError::new(ErrorKind::InvalidRequest, "bad json").with("line", 1),
    ));
    let pushed = Notification::event(
        3,
        Event {
            seq: 9,
            ts: 1,
            kind: "page.nav".into(),
            page: Some(page()),
            action: None,
            data: json!({"url": "https://example.com/"}),
        },
    );
    round_trip(pushed.clone());
    // On the wire: a JSON-RPC notification whose params are the event plus its subscription.
    assert_eq!(
        serde_json::to_value(&pushed).unwrap(),
        json!({"jsonrpc": "2.0", "method": "event", "params": {
            "subscription": 3, "seq": 9, "ts": 1, "kind": "page.nav", "page": page().0,
            "data": {"url": "https://example.com/"}
        }})
    );
    round_trip(Notification::lagged(3, 1_000));
    assert_eq!(
        serde_json::to_value(Notification::lagged(3, 1_000)).unwrap(),
        json!({"jsonrpc": "2.0", "method": "events.lagged", "params": {"subscription": 3, "since_ts": 1000}})
    );
}

/// The examples in `docs/design/protocol-v0.md` parse with these types.
#[test]
fn design_doc_examples_parse() {
    let req: Request = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":7,"method":"act.click","params":{"page":"p1","target":{"ref":14},"request_id":"c-91","expect_state":"s:42"}}"#,
    )
    .unwrap();
    assert_eq!(req.method, ActClick::NAME);
    let params: ActTargetParams = serde_json::from_value(req.params).unwrap();
    assert_eq!(params.target, Target::Ref(NodeRef(14)));
    assert_eq!(params.meta.expect_state, Some(StateToken("s:42".into())));

    let res: Response = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":7,"result":{"action":"a7","state":"s:43","settled_ms":340,"trusted":true,"effects":{}}}"#,
    )
    .unwrap();
    let Outcome::Result(result) = res.outcome else {
        panic!("expected a result")
    };
    let result: ActionResult = serde_json::from_value(result).unwrap();
    assert!(result.trusted);
}

#[test]
fn envelope_rejects_wrong_version_and_unknown_kinds() {
    assert!(
        serde_json::from_str::<Request>(r#"{"jsonrpc":"1.0","id":1,"method":"hello"}"#).is_err()
    );
    assert!(serde_json::from_value::<ErrorKind>(json!("nope")).is_err());
}

#[test]
fn owner_and_target_wire_shape() {
    assert_eq!(serde_json::to_value(Owner::Human).unwrap(), json!("human"));
    assert_eq!(
        serde_json::to_value(Owner::Agent(AgentId("a1".into()))).unwrap(),
        json!({"agent": "a1"})
    );
    assert_eq!(
        serde_json::to_value(Target::Selector("#go".into())).unwrap(),
        json!({"selector": "#go"})
    );
}

#[test]
fn error_codes_are_unique() {
    let mut codes: Vec<i32> = ErrorKind::ALL.iter().map(|k| k.code()).collect();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), ErrorKind::ALL.len());
    let e = RpcError::new(ErrorKind::Forbidden, "not your page");
    assert_eq!(
        serde_json::to_value(&e).unwrap()["data"]["kind"],
        json!("forbidden")
    );
}

fn schema_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schema/protocol.json")
}

/// `schema/protocol.json` must match the types. Regenerate with `cargo xtask schema`.
#[test]
fn committed_schema_is_current() {
    let fresh = schema::render();
    if std::env::var_os("PW_UPDATE_SCHEMA").is_some() {
        std::fs::create_dir_all(schema_path().parent().unwrap()).unwrap();
        std::fs::write(schema_path(), &fresh).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(schema_path()).unwrap_or_default();
    assert!(
        committed == fresh,
        "schema/protocol.json is stale: run `cargo xtask schema`"
    );
}

/// The Python and TypeScript clients' protocol types must match the schema (generated with it by `cargo xtask schema`).
#[test]
fn committed_sdk_types_are_current() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (path, fresh) in [
        (
            root.join("sdk/python/purowser/_protocol.py"),
            purowser_protocol::sdk_types::python(),
        ),
        (
            root.join("sdk/typescript/src/protocol.ts"),
            purowser_protocol::sdk_types::typescript(),
        ),
    ] {
        if std::env::var_os("PW_UPDATE_SCHEMA").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &fresh).unwrap();
            continue;
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == fresh,
            "{} is stale: run `cargo xtask schema`",
            path.display()
        );
    }
}

/// `docs/reference/protocol.md` must match the types (generated with the schema by `cargo xtask schema`).
#[test]
fn committed_reference_is_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/protocol.md");
    let fresh = schema::reference();
    if std::env::var_os("PW_UPDATE_SCHEMA").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &fresh).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == fresh,
        "docs/reference/protocol.md is stale: run `cargo xtask schema`"
    );
}

/// `docs/reference/capabilities.md` must match the platforms' conformance results.
#[test]
fn committed_capabilities_is_current() {
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference");
    let mut files: Vec<PathBuf> = std::fs::read_dir(docs.join("capabilities"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let platforms: Vec<Value> = files
        .iter()
        .map(|f| serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap())
        .collect();
    let fresh = schema::capability_matrix(&platforms);
    let path = docs.join("capabilities.md");
    if std::env::var_os("PW_UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &fresh).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == fresh,
        "docs/reference/capabilities.md is stale: run `cargo xtask schema`"
    );
}

/// The names a method's params can be given in are those it reads, the ones all actions share too.
#[test]
fn a_methods_fields_are_those_it_reads() {
    let fields = schema::method_fields();
    let of = |method: &str| {
        fields[method]
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        of("act.type"),
        [
            "clear",
            "expect_state",
            "page",
            "request_id",
            "target",
            "text"
        ]
    );
    assert_eq!(of("page.reload"), ["page"]);
    assert_eq!(of("host.health"), [""; 0]);
    let listed = schema::generate();
    assert_eq!(
        fields.len(),
        listed["methods"].as_object().unwrap().len(),
        "each method is there"
    );
}

#[test]
fn schema_lists_every_method() {
    let schema = schema::generate();
    for name in methods::ALL {
        assert!(schema["methods"][name]["params"].is_object(), "{name}");
    }
}

/// No CDP / Web Inspector vocabulary on the wire.
#[test]
fn no_cdp_vocabulary() {
    const BANNED: &[&str] = &[
        "CDP",
        "DevTools",
        "devtools",
        "Inspector",
        "inspector",
        "backendNodeId",
        "nodeId",
        "objectId",
        "executionContextId",
        "targetId",
        "frameId",
        "Runtime.",
        "DOM.",
        "Target.",
        "Page.",
    ];
    // The wire and its reference document: the schema, and the reference generated from it.
    for (what, text) in [
        ("schema", schema::render()),
        ("reference", schema::reference()),
    ] {
        let hits: Vec<&str> = BANNED
            .iter()
            .copied()
            .filter(|w| text.contains(w))
            .collect();
        assert!(hits.is_empty(), "CDP vocabulary in the {what}: {hits:?}");
    }
    let text = schema::render();
    let _: Value = serde_json::from_str(&text).unwrap();
}

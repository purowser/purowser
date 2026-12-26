//! JSON Schema of the whole protocol, generated from the Rust types and committed as `schema/protocol.json`.

use std::collections::{BTreeMap, BTreeSet};

use schemars::generate::{SchemaGenerator, SchemaSettings};
use serde_json::{Map, Value, json};

use crate::envelope::{Notification, Request, Response};
use crate::error::ErrorKind;
use crate::methods::{self, Method, Visit};

struct Collect<'a> {
    generator: &'a mut SchemaGenerator,
    methods: Map<String, Value>,
}

impl Visit for Collect<'_> {
    fn visit<M: Method>(&mut self) {
        let params = self.generator.subschema_for::<M::Params>();
        let result = self.generator.subschema_for::<M::Result>();
        let doc: Vec<&str> = M::DOC.lines().map(str::trim).collect();
        self.methods.insert(
            M::NAME.to_owned(),
            json!({ "doc": doc.join(" ").trim(), "params": params, "result": result }),
        );
    }
}

/// The schema document; deterministic, so it can be compared with the committed file.
pub fn generate() -> Value {
    let mut generator = SchemaSettings::draft2020_12().into_generator();
    let request = generator.subschema_for::<Request>();
    let response = generator.subschema_for::<Response>();
    let notification = generator.subschema_for::<Notification>();
    let mut collect = Collect {
        generator: &mut generator,
        methods: Map::new(),
    };
    methods::for_each(&mut collect);
    let methods = collect.methods;
    let errors: Map<String, Value> = ErrorKind::ALL
        .iter()
        .map(|k| {
            (
                serde_json::to_value(k)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned(),
                json!(k.code()),
            )
        })
        .collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Purowser control protocol",
        "protocol": crate::PROTOCOL_VERSION,
        "envelope": { "request": request, "response": response, "notification": notification },
        "methods": methods,
        "errors": errors,
        "$defs": generator.take_definitions(true),
    })
}

struct Params {
    generator: SchemaGenerator,
    of: Vec<(&'static str, Value)>,
}

impl Visit for Params {
    fn visit<M: Method>(&mut self) {
        let params = self.generator.subschema_for::<M::Params>();
        self.of.push((M::NAME, params.into()));
    }
}

/// The fields of each method's params, by the method's name. A method passes over a field that it doesn't have: with
/// these, whoever writes the JSON by hand can be told of it.
pub fn method_fields() -> BTreeMap<&'static str, BTreeSet<String>> {
    let mut params = Params {
        generator: SchemaSettings::draft2020_12().into_generator(),
        of: Vec::new(),
    };
    methods::for_each(&mut params);
    let defs = Value::Object(params.generator.take_definitions(true));
    let fields_of = |schema: &Value| {
        let mut fields = BTreeSet::new();
        fields_in(schema, &defs, &mut fields);
        fields
    };
    params
        .of
        .iter()
        .map(|(name, schema)| (*name, fields_of(schema)))
        .collect()
}

/// The names of the properties that an object of `schema` can have.
fn fields_in(schema: &Value, defs: &Value, into: &mut BTreeSet<String>) {
    if let Some(name) = schema["$ref"]
        .as_str()
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        fields_in(&defs[name], defs, into);
    }
    if let Some(properties) = schema["properties"].as_object() {
        into.extend(properties.keys().cloned());
    }
    for parts in ["allOf", "anyOf", "oneOf"] {
        for part in schema[parts].as_array().into_iter().flatten() {
            fields_in(part, defs, into);
        }
    }
}

/// Pretty JSON with a trailing newline, as committed.
pub fn render() -> String {
    let mut s = serde_json::to_string_pretty(&generate()).unwrap();
    s.push('\n');
    s
}

/// The protocol reference (`docs/reference/protocol.md`), generated from the schema: never edited by hand.
pub fn reference() -> String {
    let schema = generate();
    let defs = &schema["$defs"];
    let mut out = String::new();
    out.push_str("# Protocol reference\n\n");
    out.push_str(&format!(
        "Generated from the Rust types (`cargo xtask schema`), with `schema/protocol.json`; don't edit by hand. \
         Protocol {}. JSON-RPC 2.0, one message per line, over the browser's control socket (or a session of \
         `purowserd`). Documentation: <https://purowser.com/docs/>.\n\n",
        crate::PROTOCOL_VERSION
    ));
    out.push_str("## Errors\n\n| Kind | Code |\n|---|---|\n");
    if let Some(errors) = schema["errors"].as_object() {
        for (kind, code) in errors {
            out.push_str(&format!("| `{kind}` | {code} |\n"));
        }
    }
    out.push_str("\nEvery error's `data` has its `kind` and, by kind, details (`reason`, `page`, `capability`, …).\n\n## Methods\n");
    let Some(methods) = schema["methods"].as_object() else {
        return out;
    };
    let mut families: Vec<&str> = methods
        .keys()
        .map(|n| n.split('.').next().unwrap_or(n))
        .collect();
    families.dedup();
    for family in families {
        out.push_str(&format!("\n### {family}\n"));
        for (name, m) in methods
            .iter()
            .filter(|(n, _)| n.split('.').next() == Some(family))
        {
            out.push_str(&format!("\n#### `{name}`\n\n"));
            if let Some(doc) = m["doc"].as_str().filter(|d| !d.is_empty()) {
                out.push_str(doc);
                out.push_str("\n\n");
            }
            out.push_str(&fields(defs, &m["params"], "Parameters"));
            out.push_str(&format!("Result: {}\n", type_name(&m["result"])));
        }
    }
    out
}

/// A parameters table, or "none".
fn fields(defs: &Value, schema: &Value, title: &str) -> String {
    let resolved = resolve(defs, schema);
    let Some(props) = resolved["properties"].as_object().filter(|p| !p.is_empty()) else {
        return format!("{title}: none.\n\n");
    };
    let required: Vec<&str> = resolved["required"]
        .as_array()
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out =
        format!("{title}:\n\n| Name | Type | Required | Description |\n|---|---|---|---|\n");
    for (name, p) in props {
        let description = p["description"]
            .as_str()
            .unwrap_or_default()
            .replace('\n', " ")
            .replace('|', "\\|");
        out.push_str(&format!(
            "| `{name}` | {} | {} | {description} |\n",
            type_name(p),
            if required.contains(&name.as_str()) {
                "yes"
            } else {
                ""
            }
        ));
    }
    out.push('\n');
    out
}

fn resolve<'a>(defs: &'a Value, schema: &'a Value) -> &'a Value {
    match schema["$ref"]
        .as_str()
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        Some(name) => &defs[name],
        None => schema,
    }
}

/// A short type: `string`, `[Node]`, `PageInfo`, `string?`.
fn type_name(schema: &Value) -> String {
    if let Some(r) = schema["$ref"]
        .as_str()
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        return format!("`{r}`");
    }
    if let Some(any) = schema["anyOf"].as_array().or(schema["oneOf"].as_array()) {
        let names: Vec<String> = any
            .iter()
            .filter(|s| s["type"] != "null")
            .map(type_name)
            .collect();
        return names.join(" or ");
    }
    match &schema["type"] {
        Value::String(t) if t == "array" => format!("[{}]", type_name(&schema["items"])),
        Value::String(t) => t.clone(),
        Value::Array(ts) => ts
            .iter()
            .filter_map(Value::as_str)
            .filter(|t| *t != "null")
            .collect::<Vec<_>>()
            .join(" or "),
        _ if schema["enum"].is_array() => schema["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| format!("`{}`", v.as_str().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join(" \\| "),
        _ => "object".into(),
    }
}

/// The capability matrix (`docs/reference/capabilities.md`) from the platforms' conformance runs
/// (`docs/reference/capabilities/<platform>.json`, written by IT-254): never edited by hand.
pub fn capability_matrix(platforms: &[Value]) -> String {
    let mut out = String::from(
        "# Capability matrix\n\nGenerated from the conformance runs (`docs/reference/capabilities/<platform>.json`, written by \
         IT-254) by `cargo xtask schema`; don't edit by hand. A method a platform lacks answers `unsupported`.\n\n",
    );
    let names: Vec<String> = platforms
        .iter()
        .map(|p| p["platform"].as_str().unwrap_or("?").to_string())
        .collect();
    out.push_str(&format!(
        "| | {} |\n|---|{}\n",
        names.join(" | "),
        "---|".repeat(names.len())
    ));
    let row = |out: &mut String, label: &str, f: &dyn Fn(&Value) -> String| {
        let cells: Vec<String> = platforms.iter().map(f).collect();
        out.push_str(&format!("| {label} | {} |\n", cells.join(" | ")));
    };
    row(&mut out, "Engine", &|p| {
        format!(
            "{} {}",
            p["engine"].as_str().unwrap_or(""),
            p["engine_version"].as_str().unwrap_or("")
        )
    });
    row(&mut out, "Trusted input", &|p| {
        if p["trusted_input"] == true {
            "yes".into()
        } else {
            "no".into()
        }
    });
    row(&mut out, "Clients passing conformance", &|p| {
        p["clients"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    });
    out.push_str("\n## Methods\n\n");
    out.push_str(&format!(
        "| Method | {} |\n|---|{}\n",
        names.join(" | "),
        "---|".repeat(names.len())
    ));
    for method in crate::methods::ALL {
        let cells: Vec<&str> = platforms
            .iter()
            .map(|p| {
                let has = p["methods"]
                    .as_array()
                    .is_some_and(|m| m.iter().any(|x| x == method));
                // The session daemon's own methods: served by `purowserd`, not by a host.
                const DAEMON: &[&str] = &[
                    "session.create",
                    "session.list",
                    "session.open",
                    "session.close",
                    "session.delete",
                    "session.attach",
                ];
                match (has, DAEMON.contains(method)) {
                    (true, _) => "yes",
                    (false, true) => "daemon",
                    (false, false) => "—",
                }
            })
            .collect();
        out.push_str(&format!("| `{method}` | {} |\n", cells.join(" | ")));
    }
    out
}

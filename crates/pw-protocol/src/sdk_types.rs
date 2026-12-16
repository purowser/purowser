//! The protocol's types for the Python and TypeScript clients, generated from the JSON schema (`schema::generate`)
//! by `cargo xtask schema` and checked by a test, so the clients never drift from the protocol.
//!
//! Every object becomes a `TypedDict` (Python, all keys optional at type level: the docs say which are required) or
//! an `interface` (TypeScript, required keys not optional); enums and constants become string literals; `oneOf` /
//! `anyOf` become unions; a nullable type becomes `Optional` / `| null`. Methods map to their params and result
//! types; error kinds to their codes.

use serde_json::Value;

use crate::schema;

const HEADER: &str = "Generated from the Purowser control protocol's schema by `cargo xtask schema`: do not edit by hand.";

fn defs(s: &Value) -> Vec<(&String, &Value)> {
    let mut v: Vec<_> = s["$defs"]
        .as_object()
        .map(|m| m.iter().collect())
        .unwrap_or_default();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

fn ref_name(r: &str) -> &str {
    r.rsplit('/').next().unwrap_or(r)
}

fn is_object_def(d: &Value) -> bool {
    d.get("properties").is_some() && d.get("type").and_then(Value::as_str) == Some("object")
}

fn doc_lines(text: &str, prefix: &str) -> String {
    text.lines()
        .map(|l| {
            if l.is_empty() {
                prefix.trim_end().to_string()
            } else {
                format!("{prefix}{l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------- TypeScript ----------

fn ts(t: &Value) -> String {
    if t == &Value::Bool(true) || t.as_object().is_some_and(|o| o.is_empty()) {
        return "unknown".into();
    }
    if let Some(r) = t.get("$ref").and_then(Value::as_str) {
        return ref_name(r).into();
    }
    if let Some(c) = t.get("const") {
        return c.to_string();
    }
    if let Some(e) = t.get("enum").and_then(Value::as_array) {
        return e
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(" | ");
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(alts) = t.get(key).and_then(Value::as_array) {
            let parts: Vec<String> = alts.iter().map(ts).collect();
            return parts.join(" | ");
        }
    }
    let one = |name: &str| -> String {
        match name {
            "string" => "string".into(),
            "integer" | "number" => "number".into(),
            "boolean" => "boolean".into(),
            "null" => "null".into(),
            "array" => format!(
                "{}[]",
                wrap_ts(&ts(t.get("items").unwrap_or(&Value::Bool(true))))
            ),
            "object" => ts_object(t),
            _ => "unknown".into(),
        }
    };
    match t.get("type") {
        Some(Value::String(n)) => one(n),
        Some(Value::Array(ns)) => ns
            .iter()
            .filter_map(Value::as_str)
            .map(one)
            .collect::<Vec<_>>()
            .join(" | "),
        _ => "unknown".into(),
    }
}

fn wrap_ts(t: &str) -> String {
    if t.contains(' ') {
        format!("({t})")
    } else {
        t.to_string()
    }
}

fn ts_object(t: &Value) -> String {
    if let Some(props) = t.get("properties").and_then(Value::as_object) {
        let req: Vec<&str> = t["required"]
            .as_array()
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut keys: Vec<_> = props.iter().collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        let fields: Vec<String> = keys
            .iter()
            .map(|(k, v)| {
                format!(
                    "{k}{}: {}",
                    if req.contains(&k.as_str()) { "" } else { "?" },
                    ts(v)
                )
            })
            .collect();
        return format!("{{ {} }}", fields.join("; "));
    }
    match t.get("additionalProperties") {
        Some(v @ Value::Object(_)) => format!("Record<string, {}>", ts(v)),
        _ => "Record<string, unknown>".into(),
    }
}

/// `sdk/typescript/src/protocol.ts`.
pub fn typescript() -> String {
    let s = schema::generate();
    let mut out = format!(
        "// {HEADER}\n\nexport const PROTOCOL_VERSION = {};\n\n",
        s["protocol"]
    );
    for (name, d) in defs(&s) {
        if let Some(doc) = d.get("description").and_then(Value::as_str) {
            out.push_str(&format!("/**\n{}\n */\n", doc_lines(doc, " * ")));
        }
        if is_object_def(d) {
            let req: Vec<&str> = d["required"]
                .as_array()
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            out.push_str(&format!("export interface {name} {{\n"));
            let mut keys: Vec<_> = d["properties"].as_object().unwrap().iter().collect();
            keys.sort_by(|a, b| a.0.cmp(b.0));
            for (k, v) in keys {
                if let Some(doc) = v.get("description").and_then(Value::as_str) {
                    out.push_str(&format!("  /**\n{}\n   */\n", doc_lines(doc, "   * ")));
                }
                let opt = if req.contains(&k.as_str()) { "" } else { "?" };
                out.push_str(&format!("  {k}{opt}: {};\n", ts(v)));
            }
            out.push_str("}\n\n");
        } else {
            out.push_str(&format!("export type {name} = {};\n\n", ts(d)));
        }
    }
    out.push_str("/** Each method's params and result. */\nexport interface Methods {\n");
    for (m, spec) in s["methods"].as_object().unwrap() {
        if let Some(doc) = spec
            .get("doc")
            .and_then(Value::as_str)
            .filter(|d| !d.is_empty())
        {
            out.push_str(&format!("  /**\n{}\n   */\n", doc_lines(doc, "   * ")));
        }
        out.push_str(&format!(
            "  \"{m}\": {{ params: {}; result: {} }};\n",
            ts(&spec["params"]),
            ts(&spec["result"])
        ));
    }
    out.push_str("}\n\nexport type MethodName = keyof Methods;\n\n/** Error kinds and their JSON-RPC codes. */\nexport const ERROR_CODES = {\n");
    for (k, v) in s["errors"].as_object().unwrap() {
        out.push_str(&format!("  {k}: {v},\n"));
    }
    out.push_str("} as const;\n\nexport type ErrorKindName = keyof typeof ERROR_CODES;\n");
    out
}

// ---------- Python ----------

/// `quoted`: names of other types as strings (in aliases, which run at import; class fields are lazy).
fn py(t: &Value, quoted: bool) -> String {
    if t == &Value::Bool(true) || t.as_object().is_some_and(|o| o.is_empty()) {
        return "Any".into();
    }
    if let Some(r) = t.get("$ref").and_then(Value::as_str) {
        return if quoted {
            format!("\"{}\"", ref_name(r))
        } else {
            ref_name(r).to_string()
        };
    }
    if let Some(c) = t.get("const") {
        return format!("Literal[{c}]");
    }
    if let Some(e) = t.get("enum").and_then(Value::as_array) {
        return format!(
            "Literal[{}]",
            e.iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(alts) = t.get(key).and_then(Value::as_array) {
            return union(alts.iter().map(|a| py(a, quoted)).collect());
        }
    }
    let one = |name: &str| -> String {
        match name {
            "string" => "str".into(),
            "integer" => "int".into(),
            "number" => "float".into(),
            "boolean" => "bool".into(),
            "null" => "None".into(),
            "array" => format!(
                "List[{}]",
                py(t.get("items").unwrap_or(&Value::Bool(true)), quoted)
            ),
            "object" => match t.get("additionalProperties") {
                Some(v @ Value::Object(_)) if t.get("properties").is_none() => {
                    format!("Dict[str, {}]", py(v, quoted))
                }
                _ => "Dict[str, Any]".into(),
            },
            _ => "Any".into(),
        }
    };
    match t.get("type") {
        Some(Value::String(n)) => one(n),
        Some(Value::Array(ns)) => union(ns.iter().filter_map(Value::as_str).map(one).collect()),
        _ => "Any".into(),
    }
}

fn union(mut parts: Vec<String>) -> String {
    parts.dedup();
    let none = parts.iter().any(|p| p == "None");
    parts.retain(|p| p != "None");
    let inner = if parts.len() == 1 {
        parts.remove(0)
    } else {
        format!("Union[{}]", parts.join(", "))
    };
    if none {
        format!("Optional[{inner}]")
    } else {
        inner
    }
}

/// `sdk/python/purowser/_protocol.py`.
pub fn python() -> String {
    let s = schema::generate();
    let mut out = format!(
        "\"\"\"{HEADER}\n\nTypes of the control protocol's params and results (`TypedDict`: every key is optional to the type checker; the \
         docs say which ones a call needs).\n\"\"\"\n\n# ruff: noqa\nfrom __future__ import annotations\n\nfrom typing import Any, Dict, \
         List, Literal, Optional, TypedDict, Union\n\nPROTOCOL_VERSION = {}\n\n",
        s["protocol"]
    );
    let all = defs(&s);
    for (name, d) in &all {
        if !is_object_def(d) {
            continue;
        }
        out.push_str(&format!("\nclass {name}(TypedDict, total=False):\n"));
        if let Some(doc) = d.get("description").and_then(Value::as_str) {
            out.push_str(&format!(
                "    \"\"\"{}\"\"\"\n\n",
                doc.replace('\\', "\\\\").replace("\"\"\"", "'''")
            ));
        }
        let mut keys: Vec<_> = d["properties"].as_object().unwrap().iter().collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        let mut any = false;
        for (k, v) in keys {
            if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || ["from", "in", "class", "def", "import", "global"].contains(&k.as_str())
            {
                continue; // not a Python identifier: reachable as a dict key all the same
            }
            out.push_str(&format!("    {k}: {}\n", py(v, false)));
            any = true;
        }
        if !any {
            out.push_str("    pass\n");
        }
        out.push('\n');
    }
    out.push_str("\n# Aliases (after the classes they name).\n");
    for (name, d) in &all {
        if !is_object_def(d) {
            out.push_str(&format!("{name} = {}\n", py(d, true)));
        }
    }
    out.push_str("\n#: Each method's params type, result type and summary.\nMETHODS: Dict[str, Dict[str, str]] = {\n");
    for (m, spec) in s["methods"].as_object().unwrap() {
        let name = |v: &Value| {
            v.get("$ref")
                .and_then(Value::as_str)
                .map_or("Any".to_string(), |r| ref_name(r).to_string())
        };
        let doc = spec
            .get("doc")
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("");
        out.push_str(&format!(
            "    \"{m}\": {{\"params\": \"{}\", \"result\": \"{}\", \"doc\": {}}},\n",
            name(&spec["params"]),
            name(&spec["result"]),
            serde_json::to_string(doc).unwrap()
        ));
    }
    out.push_str(
        "}\n\n#: Error kinds and their JSON-RPC codes.\nERROR_CODES: Dict[str, int] = {\n",
    );
    for (k, v) in s["errors"].as_object().unwrap() {
        out.push_str(&format!("    \"{k}\": {v},\n"));
    }
    out.push_str("}\n");
    out
}

//! Which models a provider has, by the provider's own word.
//!
//! The assistant's model menu doesn't end with this build: the provider the user is with says which models their
//! account or key can use, so a new one is there the day the provider has it, and one that is gone isn't offered.
//! The browser asks (the assistant's page has no credential to ask with), takes the few facts the page needs from
//! the answer, and keeps them in the profile's `assistant-models.json`: the last list stays in use while the
//! provider can't be asked. Nothing in the file is secret.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FILE: &str = "assistant-models.json";
const VERSION: u32 = 1;
/// No provider has this many: a list is cut here.
const MOST: usize = 2000;

/// One model, as its provider describes it. What a provider doesn't say is left out: the page then goes by what the
/// agent library knows of the model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    /// How much it reads at once, and how much it can answer (tokens).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    /// It takes pictures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
    /// How hard it can be asked to think ([`LEVELS`]); empty: it doesn't reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<String>>,
    /// Dollars per million tokens: read, written, read from the cache, written to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<[f64; 4]>,
}

/// The efforts the assistant offers, whatever else a provider has.
pub const LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// A provider's models, in the order to offer them, and when it was asked (ms since the epoch).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub asked_ms: u64,
    pub models: Vec<Listed>,
}

/// The lists kept, by provider.
pub type Lists = BTreeMap<String, List>;

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    lists: Lists,
}

/// The lists the profile keeps. None, or a file that can't be read: empty (they are asked for again).
pub fn load(dir: &Path) -> Lists {
    std::fs::read(dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
        .filter(|file| file.version == VERSION)
        .map(|file| file.lists)
        .unwrap_or_default()
}

/// Keeps `lists` in place of what was kept.
pub fn store(dir: &Path, lists: &Lists) -> std::io::Result<()> {
    let file = File {
        version: VERSION,
        lists: lists.clone(),
    };
    crate::session::write_file(
        &dir.join(FILE),
        &serde_json::to_vec(&file).expect("serializes"),
        true,
    )
}

/// Whether `id` can be a model's id: it goes into requests and, for one provider, into their address. OpenRouter's
/// are `vendor/model`, maybe with `:variant`.
pub fn model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b':' | b'~')
        })
}

/// The models in `provider`'s answer, in the order to offer them. `None`: not an answer to go by. An empty list is
/// none either: ChatGPT gives one to a client it finds too old.
pub fn read(provider: &str, body: &[u8]) -> Option<Vec<Listed>> {
    let answer: Value = serde_json::from_slice(body).ok()?;
    let rows = |key: &str| answer[key].as_array().map(Vec::as_slice);
    let mut models: Vec<Listed> = match provider {
        "chatgpt" => {
            let mut rows: Vec<&Value> = rows("models")?
                .iter()
                .filter(|m| m["visibility"] == "list")
                .collect();
            rows.sort_by_key(|m| m["priority"].as_i64().unwrap_or(i64::MAX));
            rows.into_iter().filter_map(chatgpt).collect()
        }
        "openai" => newest_first(rows("data")?, |m| m["created"].as_i64().unwrap_or(0))
            .filter_map(|m| named(m["id"].as_str()?, m["id"].as_str()?))
            .collect(),
        "anthropic" => newest_first(rows("data")?, |m| {
            m["created_at"].as_str().unwrap_or_default().to_string()
        })
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            named(id, m["display_name"].as_str().unwrap_or(id))
        })
        .collect(),
        "google" => rows("models")?
            .iter()
            .filter(|m| {
                m["supportedGenerationMethods"]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|way| way == "generateContent"))
            })
            .filter_map(|m| {
                let id = m["name"].as_str()?.strip_prefix("models/")?;
                named(id, m["displayName"].as_str().unwrap_or(id))
            })
            .collect(),
        "openrouter" => rows("data")?.iter().filter_map(openrouter).collect(),
        _ => return None,
    };
    models.truncate(MOST);
    (!models.is_empty()).then_some(models)
}

/// Whether `provider`'s answer says that the key isn't one: its own no, in its own words. Another refusal (a key that
/// may ask models but not list them, a limit, a page of something in between) says nothing about the key.
pub fn refuses_key(provider: &str, status: Option<isize>, body: &[u8]) -> bool {
    let Ok(answer) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    // Google says it in the details of a 400; some of its answers are a list of one.
    let error = answer
        .get("error")
        .or_else(|| answer.get(0).and_then(|a| a.get("error")));
    let Some(error) = error.filter(|e| !e.is_null()) else {
        return false;
    };
    match status {
        Some(401) => true,
        Some(400) if provider == "google" => error["details"].as_array().is_some_and(|all| {
            all.iter()
                .any(|detail| detail["reason"] == "API_KEY_INVALID")
        }),
        _ => false,
    }
}

fn newest_first<K: Ord>(
    rows: &[Value],
    when: impl Fn(&Value) -> K,
) -> impl Iterator<Item = &Value> {
    let mut rows: Vec<&Value> = rows.iter().collect();
    rows.sort_by_key(|m| std::cmp::Reverse(when(m)));
    rows.into_iter()
}

fn named(id: &str, name: &str) -> Option<Listed> {
    model_id(id).then(|| Listed {
        id: id.to_string(),
        name: name.chars().take(120).collect(),
        ..Listed::default()
    })
}

/// The efforts among `all` that the assistant offers, in its order ("none" is its "off").
fn levels<'a>(all: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    LEVELS
        .iter()
        .filter(|level| {
            all.clone()
                .any(|e| e == **level || (e == "none" && **level == "off"))
        })
        .map(|level| level.to_string())
        .collect()
}

fn chatgpt(m: &Value) -> Option<Listed> {
    let id = m["slug"].as_str()?;
    let efforts = m["supported_reasoning_levels"].as_array()?;
    Some(Listed {
        context: m["context_window"].as_u64(),
        images: m["input_modalities"]
            .as_array()
            .map(|all| all.iter().any(|kind| kind == "image")),
        levels: Some(levels(efforts.iter().filter_map(|l| l["effort"].as_str()))),
        ..named(id, m["display_name"].as_str().unwrap_or(id))?
    })
}

/// One of OpenRouter's, if it can answer in a conversation: it writes text, takes tools, and is reached at one of the
/// two addresses the assistant uses (its batch variants are reached at another only).
fn openrouter(m: &Value) -> Option<Listed> {
    let id = m["id"].as_str()?;
    let has = |list: &Value, what: &str| {
        list.as_array()
            .is_some_and(|all| all.iter().any(|v| v == what))
    };
    let reached = match m["endpoints"].as_array() {
        Some(all) => all.iter().filter_map(Value::as_str).any(|address| {
            address.ends_with("/chat/completions") || address.ends_with("/messages")
        }),
        None => !id.ends_with(":batch"),
    };
    if !reached
        || !has(&m["architecture"]["output_modalities"], "text")
        || !has(&m["supported_parameters"], "tools")
    {
        return None;
    }
    let reasoning = &m["reasoning"];
    let efforts = if !reasoning.is_object() {
        Vec::new()
    } else if let Some(all) = reasoning["supported_efforts"].as_array() {
        levels(all.iter().filter_map(Value::as_str))
    } else {
        // It reasons and doesn't say how hard it can be asked to: the plain ones, and "off" unless it always does.
        let always = reasoning["mandatory"] == true;
        LEVELS[usize::from(always)..5]
            .iter()
            .map(|level| level.to_string())
            .collect()
    };
    let price = |what: &str| {
        m["pricing"][what]
            .as_str()
            .and_then(|p| p.parse::<f64>().ok())
            .filter(|p| p.is_finite() && *p >= 0.0)
            .map(|p| p * 1_000_000.0)
    };
    let size = |v: &Value| v.as_u64().filter(|n| *n > 0);
    Some(Listed {
        context: size(&m["top_provider"]["context_length"]).or_else(|| size(&m["context_length"])),
        output: size(&m["top_provider"]["max_completion_tokens"]),
        images: Some(has(&m["architecture"]["input_modalities"], "image")),
        levels: Some(efforts),
        price: price("prompt")
            .zip(price("completion"))
            .map(|(read, written)| {
                [
                    read,
                    written,
                    price("input_cache_read").unwrap_or(0.0),
                    price("input_cache_write").unwrap_or(0.0),
                ]
            }),
        ..named(id, m["name"].as_str().unwrap_or(id))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(models: &[Listed]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn chatgpts_list_is_in_its_order_without_the_hidden_ones() {
        let model = |slug: &str, priority: u32, visibility: &str| {
            json!({
                "slug": slug, "display_name": slug.to_uppercase(), "priority": priority, "visibility": visibility,
                "context_window": 272_000, "input_modalities": ["text", "image", "audio"],
                "supported_reasoning_levels": [{ "effort": "low" }, { "effort": "high" }, { "effort": "ultra" }],
            })
        };
        let body = json!({ "models": [
            model("gpt-b", 4, "list"), model("codex-review", 2, "hide"), model("gpt-a", 1, "list"),
            model("not an id", 3, "list"),
        ]});
        let models = read("chatgpt", body.to_string().as_bytes()).expect("a list");
        assert_eq!(ids(&models), ["gpt-a", "gpt-b"]);
        assert_eq!(
            models[0],
            Listed {
                id: "gpt-a".into(),
                name: "GPT-A".into(),
                context: Some(272_000),
                images: Some(true),
                // What only that provider's own tool can do isn't offered.
                levels: Some(vec!["low".into(), "high".into()]),
                ..Listed::default()
            }
        );
        // What it gives a client it finds too old: no list.
        assert_eq!(read("chatgpt", br#"{"models":[]}"#), None);
        assert_eq!(read("chatgpt", b"<html>blocked</html>"), None);
        assert_eq!(read("chatgpt", br#"{"error":"token_expired"}"#), None);
    }

    #[test]
    fn a_keys_list_is_newest_first() {
        let openai = json!({ "object": "list", "data": [
            { "id": "gpt-old", "created": 10 }, { "id": "gpt-new", "created": 30 }, { "id": "gpt-mid", "created": 20 },
        ]});
        assert_eq!(
            ids(&read("openai", openai.to_string().as_bytes()).unwrap()),
            ["gpt-new", "gpt-mid", "gpt-old"]
        );
        let anthropic = json!({ "data": [
            { "id": "claude-a", "display_name": "Claude A", "created_at": "2026-03-01T00:00:00Z" },
            { "id": "claude-b", "display_name": "Claude B", "created_at": "2026-11-01T00:00:00Z" },
        ], "has_more": false });
        let models = read("anthropic", anthropic.to_string().as_bytes()).unwrap();
        assert_eq!(
            (ids(&models), models[0].name.as_str()),
            (vec!["claude-b", "claude-a"], "Claude B")
        );
        let google = json!({ "models": [
            { "name": "models/gemini-x", "displayName": "Gemini X", "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/embed-x", "displayName": "Embed X", "supportedGenerationMethods": ["embedContent"] },
        ]});
        assert_eq!(
            ids(&read("google", google.to_string().as_bytes()).unwrap()),
            ["gemini-x"]
        );
    }

    #[test]
    fn openrouters_list_has_only_what_can_talk_and_use_tools() {
        let model = |id: &str, more: Value| {
            let mut m = json!({
                "id": id, "name": id, "context_length": 1000,
                "architecture": { "input_modalities": ["text", "image"], "output_modalities": ["text"] },
                "supported_parameters": ["tools", "reasoning"],
                "endpoints": ["/api/v1/chat/completions", "/api/v1/responses"],
                "top_provider": { "context_length": 900, "max_completion_tokens": 64 },
                "pricing": { "prompt": "0.000001", "completion": "0.000005", "input_cache_read": "0.0000001" },
                "reasoning": { "mandatory": false, "supported_efforts": ["high", "low", "none"] },
            });
            for (k, v) in more.as_object().unwrap() {
                m[k] = v.clone();
            }
            m
        };
        let body = json!({ "data": [
            model("a/talks", json!({})),
            model("a/talks:batch", json!({ "endpoints": ["/api/v1/batches"] })),
            model("a/draws", json!({ "architecture": { "input_modalities": ["text"], "output_modalities": ["image"] } })),
            model("a/no-tools", json!({ "supported_parameters": ["temperature"] })),
            model("a/plain", json!({ "reasoning": null })),
            model("a/always", json!({ "reasoning": { "mandatory": true } })),
        ]});
        let models = read("openrouter", body.to_string().as_bytes()).unwrap();
        assert_eq!(ids(&models), ["a/talks", "a/plain", "a/always"]);
        let first = &models[0];
        assert_eq!(
            (first.context, first.output, first.images),
            (Some(900), Some(64), Some(true))
        );
        assert_eq!(first.levels.as_ref().unwrap(), &["off", "low", "high"]);
        let price = first.price.unwrap();
        assert!((price[0] - 1.0).abs() < 1e-9 && (price[1] - 5.0).abs() < 1e-9);
        assert!((price[2] - 0.1).abs() < 1e-9 && price[3] == 0.0);
        assert!(models[1].levels.as_ref().unwrap().is_empty());
        assert_eq!(
            models[2].levels.as_ref().unwrap(),
            &["minimal", "low", "medium", "high"]
        );
    }

    #[test]
    fn a_providers_no_to_a_key_is_told_from_other_refusals() {
        let no = br#"{"error":{"message":"invalid"}}"#;
        for provider in ["openai", "anthropic", "openrouter", "google"] {
            assert!(refuses_key(provider, Some(401), no), "{provider}");
            // It may not list, or not now; or something between here and there answered.
            for status in [403, 404, 429, 500] {
                assert!(
                    !refuses_key(provider, Some(status), no),
                    "{provider} {status}"
                );
            }
            assert!(!refuses_key(provider, Some(401), b"<html>proxy</html>"));
            assert!(!refuses_key(provider, None, b""));
        }
        let google =
            br#"{"error":{"code":400,"details":[{"@type":"x","reason":"API_KEY_INVALID"}]}}"#;
        assert!(refuses_key("google", Some(400), google));
        assert!(!refuses_key("openai", Some(400), google));
        assert!(!refuses_key("google", Some(400), no));
    }

    #[test]
    fn lists_are_kept_and_a_broken_file_is_none() {
        let dir = std::env::temp_dir().join(format!("pw-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).is_empty());
        let mut lists = Lists::new();
        lists.insert(
            "chatgpt".into(),
            List {
                asked_ms: 7,
                models: vec![named("gpt-a", "GPT A").unwrap()],
            },
        );
        store(&dir, &lists).unwrap();
        assert_eq!(load(&dir), lists);
        std::fs::write(dir.join(FILE), b"{\"version\":9}").unwrap();
        assert!(load(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

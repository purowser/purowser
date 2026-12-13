//! JSON-RPC 2.0 framing.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::RpcError;
use crate::types::Event;

/// The `"jsonrpc": "2.0"` marker; any other value is rejected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum JsonRpc {
    #[default]
    #[serde(rename = "2.0")]
    V2,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    String(String),
}

/// A call. `params` stays raw here and is parsed with the method's `Params` type once `method` is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub jsonrpc: JsonRpc,
    pub id: Id,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Result(Value),
    Error(RpcError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    pub jsonrpc: JsonRpc,
    /// `null` only when the request couldn't be parsed far enough to read its id.
    pub id: Option<Id>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

impl Response {
    pub fn ok(id: Id, result: impl Serialize) -> Self {
        let result = serde_json::to_value(result).expect("protocol results always serialize");
        Self {
            jsonrpc: JsonRpc::V2,
            id: Some(id),
            outcome: Outcome::Result(result),
        }
    }

    pub fn err(id: Option<Id>, error: RpcError) -> Self {
        Self {
            jsonrpc: JsonRpc::V2,
            id,
            outcome: Outcome::Error(error),
        }
    }
}

/// Server → client push (no `id`), on a connection with an `events.subscribe` subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Notification {
    pub jsonrpc: JsonRpc,
    #[serde(flatten)]
    pub push: Push,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum Push {
    /// One event of a subscription.
    #[serde(rename = "event")]
    Event(PushedEvent),
    /// The subscriber fell behind and events were dropped from its stream; they are in the journal
    /// (`journal.query` with `since_ts`). The stream goes on with the oldest event still buffered.
    #[serde(rename = "events.lagged")]
    Lagged(Lagged),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PushedEvent {
    pub subscription: u64,
    #[serde(flatten)]
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lagged {
    pub subscription: u64,
    /// Time of the last event delivered before the gap (ms since the epoch): read the journal from here.
    pub since_ts: u64,
}

impl Notification {
    pub fn event(subscription: u64, event: Event) -> Self {
        Self {
            jsonrpc: JsonRpc::V2,
            push: Push::Event(PushedEvent {
                subscription,
                event,
            }),
        }
    }

    pub fn lagged(subscription: u64, since_ts: u64) -> Self {
        Self {
            jsonrpc: JsonRpc::V2,
            push: Push::Lagged(Lagged {
                subscription,
                since_ts,
            }),
        }
    }
}

/// The largest message a peer may send: one line of JSON. Uploads are the largest requests.
pub const MAX_MESSAGE: u64 = 64 * 1024 * 1024;

/// Reads one message line into `line`, at most [`MAX_MESSAGE`] bytes. `Ok(false)` at the end of the stream; an
/// error for a longer line (the connection can't be resynchronised after one: close it).
pub fn read_message(
    reader: &mut impl std::io::BufRead,
    line: &mut String,
) -> std::io::Result<bool> {
    read_limited(reader, line, MAX_MESSAGE)
}

/// As `read_message` with a smaller limit for a transport that doesn't carry uploads.
pub fn read_limited(
    reader: &mut impl std::io::BufRead,
    line: &mut String,
    limit: u64,
) -> std::io::Result<bool> {
    use std::io::{BufRead, Read};
    let limit = limit.min(MAX_MESSAGE);
    line.clear();
    let n = reader.by_ref().take(limit + 1).read_line(line)?;
    if n as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("a message over {limit} bytes"),
        ));
    }
    Ok(n > 0)
}

#[cfg(test)]
mod message_tests {
    use super::*;

    #[test]
    fn a_long_line_is_refused() {
        let mut line = String::new();
        let mut short = std::io::Cursor::new(b"{}\n{\"a\":1}\n".to_vec());
        assert!(read_message(&mut short, &mut line).unwrap());
        assert_eq!(line, "{}\n");
        assert!(read_message(&mut short, &mut line).unwrap());
        assert!(!read_message(&mut short, &mut line).unwrap());
        let mut long = std::io::Cursor::new(vec![b'x'; MAX_MESSAGE as usize + 2]);
        assert!(read_message(&mut long, &mut line).is_err());
    }
}

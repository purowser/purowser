//! Purowser control protocol: the wire types shared by the daemon, engine hosts and clients.
//!
//! JSON-RPC 2.0, newline-delimited, over a Unix socket (`docs/design/protocol-v0.md`). These Rust types are the
//! single source of truth; the JSON Schema under `schema/` is generated from them.

pub mod delta;
pub mod envelope;
pub mod error;
pub mod features;
pub mod js;
pub mod methods;
pub mod net;
pub mod notes;
pub mod schema;
pub mod sdk_types;
pub mod sends;
pub mod types;
pub mod workflow;

pub use envelope::{
    Id, JsonRpc, MAX_MESSAGE, Notification, Outcome, Request, Response, read_message,
};
pub use error::{ErrorData, ErrorKind, RpcError};
pub use methods::Method;

/// `major.minor`. Minor versions only add optional fields and methods; clients ignore unknown fields.
pub const PROTOCOL_VERSION: &str = "0.1";

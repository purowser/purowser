//! Features a client turns on for its connection (`hello` `features`): parts of the protocol that aren't there
//! unless asked for.
//!
//! **Speculative workflows** (plan): mid-task, an agent turns what it just did into a workflow
//! for the remaining items and hands them to a background run (`workflow.spawn`, `workflow.status`,
//! `workflow.cancel`, `workflow.resume`). "Speculative": the workflow is an unproven draft, tried on the agent's own
//! items first and stopped when it doesn't hold. Without the feature those methods answer `unsupported`, and a
//! server's `hello` doesn't list them.
//!
//! It is turned on where an agent's access starts: `purowser-mcp`, `pw`, `purowserd` and the browser itself all take
//! `--speculative-workflows` (the MCP server and `pw` then ask for the feature; the daemon's sessions and a browser
//! started with it have it for every connection).

/// The feature's name in `hello` `features`.
pub const SPECULATIVE_WORKFLOWS: &str = "speculative_workflows";

/// The flag that turns it on (`purowser-mcp`, `pw`, `purowserd`, `purowser`).
pub const SPECULATIVE_WORKFLOWS_FLAG: &str = "--speculative-workflows";

/// The methods that need it.
pub const SPECULATIVE_WORKFLOW_METHODS: [&str; 4] = [
    "workflow.spawn",
    "workflow.status",
    "workflow.cancel",
    "workflow.resume",
];

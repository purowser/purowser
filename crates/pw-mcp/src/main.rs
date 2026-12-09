//! `purowser-mcp`: MCP server over stdio for a running Purowser (started with `--control`).
//!
//! ```text
//! purowser-mcp [--profile <dir> | --socket <path>] [--agent <name>] [--session <id>] [--tools <groups>]
//!              [--speculative-workflows]
//! ```
//! `--agent` names the agent identity (default `mcp`); its tabs and notes are its own and survive reconnects. The
//! name is claimed with a secret kept in `~/Library/Application Support/Purowser/agents/<name>.secret`.
//! `--tools` names the tool groups listed from the start: `code` (the default: a few tools, the work done in
//! scripts), `core` (one tool per action), `all`, or e.g. `core,workflows`; the model turns on others with
//! `more_tools`.
//! `--speculative-workflows` turns that feature on (`pw_protocol::features`): `spawn_workflow` and `background_run`
//! are then listed with the core tools, and the browser is asked for the feature. Without it neither exists here.

use std::path::PathBuf;
use std::process::ExitCode;

use pw_mcp::client::{Client, Endpoint, agent_token, default_daemon_socket, default_profile};
use pw_mcp::server::ToolGroups;

fn main() -> ExitCode {
    let mut socket: Option<PathBuf> = None;
    let mut profile: Option<PathBuf> = None;
    let mut agent = "mcp".to_string();
    let mut session: Option<String> = None;
    // What a client gets when it names no tools: scripts (`code`).
    let mut groups = ToolGroups::code();
    let mut speculative = false;
    let mut pace: Option<String> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let value =
            |it: &mut dyn Iterator<Item = String>| it.next().ok_or(format!("{a} needs a value"));
        let r = match a.as_str() {
            "--socket" => value(&mut it).map(|v| socket = Some(v.into())),
            "--profile" => value(&mut it).map(|v| profile = Some(v.into())),
            "--agent" => value(&mut it).map(|v| agent = v),
            "--session" => value(&mut it).map(|v| session = Some(v)),
            "--tools" => value(&mut it).and_then(|v| ToolGroups::parse(&v).map(|g| groups = g)),
            "--pace" => value(&mut it).map(|v| pace = Some(v)),
            f if f == pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG => {
                speculative = true;
                Ok(())
            }
            "-h" | "--help" => {
                eprintln!(
                    "usage: purowser-mcp [--profile <dir> | --socket <path>] [--agent <name>] [--session <id>] \
                     [--tools all|core,<group>,…] [--pace instant|quick|person] [--speculative-workflows]"
                );
                return ExitCode::SUCCESS;
            }
            other => Err(format!("unknown argument: {other}")),
        };
        if let Err(e) = r {
            eprintln!("purowser-mcp: {e}");
            return ExitCode::FAILURE;
        }
    }
    // Connected lazily: the server starts even before the browser does. A profile's socket path is re-read on
    // every connect (the browser may start, or turn agent control on, later).
    let endpoint = match (session, socket, profile.or_else(default_profile)) {
        // A daemon session: `--socket` then names the daemon's socket.
        (Some(session), socket, _) => Endpoint::Session {
            daemon: socket.unwrap_or_else(default_daemon_socket),
            session,
        },
        (None, Some(s), _) => Endpoint::Socket(s),
        (None, None, Some(p)) => Endpoint::Profile(p),
        (None, None, None) => {
            eprintln!("purowser-mcp: HOME is not set; pass --socket");
            return ExitCode::FAILURE;
        }
    };
    let token = match agent_token(&agent) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("purowser-mcp: could not keep the agent secret ({e}); using the bare name");
            agent.clone()
        }
    };
    let stdin = std::io::stdin();
    match pw_mcp::server::serve_with(
        stdin.lock(),
        std::io::stdout(),
        {
            let mut client = Client::new(endpoint, token);
            if speculative {
                client = client.with_feature(pw_protocol::features::SPECULATIVE_WORKFLOWS);
            }
            if let Some(pace) = &pace {
                client = client.with_pace(pace);
            }
            client
        },
        groups,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("purowser-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

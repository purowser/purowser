//! The command that starts Purowser's MCP server on this Mac, for an MCP client's configuration.

use std::path::{Path, PathBuf};

use pw_protocol::{ErrorKind, RpcError};
use serde::Serialize;

use crate::Result;

/// How an MCP client starts Purowser's MCP server: run `command` with `args`. Serializes to the
/// `{"command", "args"}` entry MCP client configurations take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpCommand {
    pub command: String,
    pub args: Vec<String>,
}

/// What the server is started with; whatever is left out keeps the server's own default (the agent `mcp`, the
/// default profile, its tools).
#[derive(Debug, Clone, Default)]
pub struct McpOptions {
    /// The agent's name.
    pub agent: Option<String>,
    /// A profile other than the default one.
    pub profile: Option<PathBuf>,
    /// A control socket, in place of a profile.
    pub socket: Option<PathBuf>,
    /// A headless session of `purowserd`.
    pub session: Option<String>,
    /// Tool groups (`all`, or `core` and groups).
    pub tools: Vec<String>,
    /// `instant`, `quick` or `person`.
    pub pace: Option<String>,
    pub speculative_workflows: bool,
    /// The app bundle; else `PUROWSER_APP`, else /Applications and ~/Applications.
    pub app: Option<PathBuf>,
}

/// The command that starts Purowser's MCP server on this Mac (`purowser-mcp` in the app), with the options as its
/// arguments. Fails with `unsupported` when the app isn't there (the error's `looked_in` says where it looked), or
/// off macOS; `invalid_request` for both a profile and a socket.
///
/// ```no_run
/// let cmd = purowser::mcp_command(&purowser::McpOptions {
///     agent: Some("my-assistant".into()),
///     ..Default::default()
/// })?;
/// println!("{}", serde_json::json!({ "mcpServers": { "purowser": cmd } }));
/// # Ok::<(), purowser::Error>(())
/// ```
pub fn mcp_command(options: &McpOptions) -> Result<McpCommand> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    let env_app = std::env::var_os("PUROWSER_APP").map(PathBuf::from);
    mcp_command_in(
        &Lookup {
            macos: cfg!(target_os = "macos"),
            env_app: env_app.as_deref(),
            home: home.as_deref(),
            system_apps: Path::new("/Applications"),
        },
        options,
    )
}

/// Where the lookup happens (tests give their own).
struct Lookup<'a> {
    macos: bool,
    /// `PUROWSER_APP` (empty counts as unset).
    env_app: Option<&'a Path>,
    /// The user's home; without one, only the system's Applications folder is looked in.
    home: Option<&'a Path>,
    system_apps: &'a Path,
}

fn mcp_command_in(at: &Lookup, options: &McpOptions) -> Result<McpCommand> {
    if !at.macos {
        return Err(RpcError::new(
            ErrorKind::Unsupported,
            "Purowser's MCP server runs on macOS",
        )
        .with("capability", "mcp"));
    }
    if options.profile.is_some() && options.socket.is_some() {
        return Err(RpcError::new(
            ErrorKind::InvalidRequest,
            "give a profile or a socket, not both",
        ));
    }
    // A given app (or PUROWSER_APP) alone: a wrong path is an error, never another copy.
    let env_app = at.env_app.filter(|p| !p.as_os_str().is_empty());
    let bundles: Vec<PathBuf> = match options.app.as_deref().or(env_app) {
        Some(app) => vec![absolute(app, at.home)],
        None => std::iter::once(at.system_apps.join("Purowser.app"))
            .chain(at.home.map(|h| h.join("Applications/Purowser.app")))
            .collect(),
    };
    let looked: Vec<PathBuf> = bundles
        .iter()
        .map(|b| b.join("Contents/MacOS/purowser-mcp"))
        .collect();
    let shown: Vec<String> = looked.iter().map(|p| text(p)).collect();
    let Some(command) = looked.iter().find(|p| runnable(p)) else {
        return Err(RpcError::new(
            ErrorKind::Unsupported,
            format!(
                "Purowser's MCP server isn't installed: no {}",
                shown.join(" or ")
            ),
        )
        .with("capability", "mcp")
        .with("looked_in", shown));
    };
    let mut args = Vec::new();
    let mut arg = |flag: &str, value: String| {
        args.push(flag.to_string());
        args.push(value);
    };
    if let Some(agent) = &options.agent {
        arg("--agent", agent.clone());
    }
    if let Some(profile) = &options.profile {
        arg("--profile", text(&absolute(profile, at.home)));
    }
    if let Some(socket) = &options.socket {
        arg("--socket", text(&absolute(socket, at.home)));
    }
    if let Some(session) = &options.session {
        arg("--session", session.clone());
    }
    if !options.tools.is_empty() {
        arg("--tools", options.tools.join(","));
    }
    if let Some(pace) = &options.pace {
        arg("--pace", pace.clone());
    }
    if options.speculative_workflows {
        args.push(pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG.to_string());
    }
    Ok(McpCommand {
        command: text(command),
        args,
    })
}

fn absolute(path: &Path, home: Option<&Path>) -> PathBuf {
    let path = match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    };
    std::path::absolute(&path).unwrap_or(path)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder of its own per test (tests run in parallel), removed when dropped.
    struct Home(PathBuf);
    impl Home {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "pw-mcp-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Home(dir)
        }
        fn bundle(&self, under: &str, executable: bool) -> PathBuf {
            let app = self.0.join(under).join("Purowser.app");
            let dir = app.join("Contents/MacOS");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("purowser-mcp");
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            let mode = if executable { 0o700 } else { 0o600 };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            app
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The lookup, with a folder under the test's home standing in for the system's /Applications.
    fn run(
        home: &Home,
        env_app: Option<&Path>,
        macos: bool,
        options: &McpOptions,
    ) -> Result<McpCommand> {
        let system = home.0.join("System Applications");
        mcp_command_in(
            &Lookup {
                macos,
                env_app,
                home: Some(&home.0),
                system_apps: &system,
            },
            options,
        )
    }

    #[test]
    fn an_empty_purowser_app_is_unset_and_no_home_looks_only_in_the_system_folder() {
        let h = Home::new();
        let app = h.bundle("System Applications", true);
        let cmd = run(&h, Some(Path::new("")), true, &McpOptions::default()).unwrap();
        assert_eq!(cmd.command, text(&app.join("Contents/MacOS/purowser-mcp")));
        let system = h.0.join("Elsewhere");
        let e = mcp_command_in(
            &Lookup {
                macos: true,
                env_app: None,
                home: None,
                system_apps: &system,
            },
            &McpOptions::default(),
        )
        .unwrap_err();
        assert_eq!(
            e.data.detail["looked_in"],
            serde_json::json!([text(
                &system.join("Purowser.app/Contents/MacOS/purowser-mcp")
            )])
        );
    }

    #[test]
    fn the_users_applications_folder_and_only_the_options_given() {
        let h = Home::new();
        let app = h.bundle("Applications", true);
        let cmd = run(&h, None, true, &McpOptions::default()).unwrap();
        assert_eq!(cmd.command, text(&app.join("Contents/MacOS/purowser-mcp")));
        assert!(cmd.args.is_empty());
        assert_eq!(
            serde_json::to_value(&cmd).unwrap(),
            serde_json::json!({ "command": cmd.command, "args": [] })
        );
    }

    #[test]
    fn every_option_becomes_its_argument() {
        let h = Home::new();
        let app = h.bundle("Elsewhere", true);
        let options = McpOptions {
            agent: Some("my-assistant".into()),
            profile: Some(h.0.join("a profile")),
            session: Some("s1".into()),
            tools: vec!["core".into(), "network".into()],
            pace: Some("instant".into()),
            speculative_workflows: true,
            app: Some(app.clone()),
            ..Default::default()
        };
        let cmd = run(&h, None, true, &options).unwrap();
        let profile = text(&h.0.join("a profile"));
        assert_eq!(
            cmd.args,
            [
                "--agent",
                "my-assistant",
                "--profile",
                &profile,
                "--session",
                "s1",
                "--tools",
                "core,network",
                "--pace",
                "instant",
                "--speculative-workflows"
            ]
        );
        let socket = McpOptions {
            socket: Some(h.0.join("pw.sock")),
            tools: vec!["all".into()],
            app: Some(app),
            ..Default::default()
        };
        let sock = text(&h.0.join("pw.sock"));
        assert_eq!(
            run(&h, None, true, &socket).unwrap().args,
            ["--socket", &sock, "--tools", "all"]
        );
    }

    #[test]
    fn a_given_app_without_the_server_is_an_error_not_another_copy() {
        let h = Home::new();
        h.bundle("Applications", true);
        let missing = h.0.join("Missing.app");
        let given = McpOptions {
            app: Some(missing.clone()),
            ..Default::default()
        };
        for (env, options) in [
            (None, &given),
            (Some(missing.as_path()), &McpOptions::default()),
        ] {
            let e = run(&h, env, true, options).unwrap_err();
            assert_eq!(e.kind(), ErrorKind::Unsupported);
            assert_eq!(
                e.data.detail["looked_in"],
                serde_json::json!([text(&missing.join("Contents/MacOS/purowser-mcp"))])
            );
        }
    }

    #[test]
    fn not_installed_says_where_it_looked_and_a_server_that_cant_run_doesnt_count() {
        let h = Home::new();
        let e = run(&h, None, true, &McpOptions::default()).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert!(e.message.contains("isn't installed"), "{}", e.message);
        assert_eq!(e.data.detail["looked_in"].as_array().unwrap().len(), 2);
        h.bundle("Applications", false);
        assert!(run(&h, None, true, &McpOptions::default()).is_err());
    }

    #[test]
    fn off_macos_and_a_profile_with_a_socket_are_refused() {
        let h = Home::new();
        let app = h.bundle("", true);
        let with_app = McpOptions {
            app: Some(app.clone()),
            ..Default::default()
        };
        assert_eq!(
            run(&h, None, false, &with_app).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        let both = McpOptions {
            app: Some(app),
            profile: Some("/p".into()),
            socket: Some("/s".into()),
            ..Default::default()
        };
        assert_eq!(
            run(&h, None, true, &both).unwrap_err().kind(),
            ErrorKind::InvalidRequest
        );
    }
}

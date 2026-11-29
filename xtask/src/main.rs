//! Project tasks: `cargo xtask <command>`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let release = args.iter().any(|a| a == "--release");
    let hooks = args.iter().any(|a| a == "--hooks");
    let passthrough: Vec<String> = args
        .iter()
        .skip_while(|a| *a != "--")
        .skip(1)
        .cloned()
        .collect();
    let result = match args.first().map(String::as_str) {
        Some("check") => check(),
        Some("bundle") => bundle(release, hooks).map(|app| println!("{}", app.display())),
        Some("run") => bundle(release, hooks).and_then(|app| run(&app, &passthrough)),
        Some("it") => it(&passthrough),
        Some("lint") => lint(),
        Some("schema") => schema(),
        Some("stress") => stress(&args[1..]),
        Some("clean-stores") => clean_stores(args.iter().any(|a| a == "--delete")),
        Some("assistant-pi") => assistant_pi(),
        _ => Err("usage: cargo xtask <check | assistant-pi | bundle [--release] [--hooks] | run [--release] [--hooks] [-- args] | it [-- test filter] | schema | clean-stores [--delete]>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let ok = Command::new("cargo")
        .args(args)
        .current_dir(root())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(format!("cargo {} failed", args.join(" ")))
    }
}

/// Rebuilds the assistant's pi bundle (`crates/pw-macos/src/assistant/pi.js` and its notices) from the pinned packages
/// in `crates/pw-macos/assistant-pi`: installs exactly what the lockfile names, without running any package's install
/// script, then bundles, runs a scripted agent turn in the bundle as its check, and writes the notices. Needs Node and
/// npm; only run when the pinned versions change (the bundle is committed).
fn assistant_pi() -> Result<(), String> {
    let dir = root().join("crates/pw-macos/assistant-pi");
    let run = |program: &str, args: &[&str]| -> Result<(), String> {
        let ok = Command::new(program)
            .args(args)
            .current_dir(&dir)
            .status()
            .map_err(|e| format!("{program}: {e}"))?
            .success();
        if ok {
            Ok(())
        } else {
            Err(format!("{program} {} failed", args.join(" ")))
        }
    };
    run(
        "npm",
        &["ci", "--ignore-scripts", "--no-audit", "--no-fund"],
    )?;
    run("node", &["build.mjs"])
}

/// fmt + clippy + tests + cargo-deny. Must pass before every commit.
fn check() -> Result<(), String> {
    let steps: &[(&str, &[&str])] = &[
        ("fmt", &["fmt", "--all", "--check"]),
        (
            "clippy",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        (
            "clippy (test-hooks)",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--features",
                "pw-macos/test-hooks",
                "--",
                "-D",
                "warnings",
            ],
        ),
        ("test", &["test", "--workspace", "--quiet"]),
        (
            "deny",
            &[
                "deny",
                "--log-level",
                "error",
                "check",
                "licenses",
                "bans",
                "sources",
            ],
        ),
    ];
    eprintln!("==> lint");
    lint()?;
    for (name, args) in steps {
        eprintln!("==> {name}");
        cargo(args).map_err(|_| format!("check: {name} failed"))?;
    }
    eprintln!("xtask check: ok");
    Ok(())
}

const BUNDLE_ID: &str = "dev.purowser.Purowser";

/// Builds `target/<profile>/Purowser.app` (always develop through the bundle).
/// `optimized` + `hooks` builds the `profiling` profile (release optimizations, test hooks; never shipped).
fn bundle(release: bool, hooks: bool) -> Result<PathBuf, String> {
    bundle_profile(release, hooks, false)
}

fn bundle_profile(release: bool, hooks: bool, optimized: bool) -> Result<PathBuf, String> {
    if release && hooks {
        return Err("test hooks are never built into release bundles (G1-08)".into());
    }
    let profiling = optimized && hooks;
    // The app, the session daemon (which starts hosts from the app binary next to it), the `pw` CLI and the MCP
    // server (both start the daemon next to them when needed), and the script worker the app starts.
    let mut args = vec![
        "build",
        "-p",
        "pw-macos",
        "-p",
        "pw-daemon",
        "-p",
        "pw-cli",
        "-p",
        "pw-mcp",
        "-p",
        "pw-script",
    ];
    if release {
        args.push("--release");
    }
    if profiling {
        args.extend(["--profile", "profiling"]);
    }
    if hooks {
        args.extend(["--features", "pw-macos/test-hooks"]);
    }
    cargo(&args)?;
    let profile_dir = root().join("target").join(if release {
        "release"
    } else if profiling {
        "profiling"
    } else {
        "debug"
    });
    let app = profile_dir.join("Purowser.app");
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).map_err(|e| e.to_string())?;
    for bin in [
        "purowser",
        "purowserd",
        "pw",
        "purowser-mcp",
        "purowser-script",
    ] {
        // A new file, not the old one overwritten in place: macOS caches a binary's code signature by file, and a
        // signed binary rewritten where it was is killed at launch (SIGKILL) until the file is replaced.
        let to = macos.join(bin);
        let _ = std::fs::remove_file(&to);
        std::fs::copy(profile_dir.join(bin), &to).map_err(|e| e.to_string())?;
    }
    std::fs::write(app.join("Contents/Info.plist"), info_plist()).map_err(|e| e.to_string())?;
    // The app icon (source: crates/pw-macos/resources/icon.svg; docs/design.md says how to regenerate it).
    let resources = app.join("Contents/Resources");
    std::fs::create_dir_all(&resources).map_err(|e| e.to_string())?;
    std::fs::copy(
        root().join("crates/pw-macos/resources/Purowser.icns"),
        resources.join("Purowser.icns"),
    )
    .map_err(|e| e.to_string())?;

    // Debug builds get get-task-allow so `leaks` / Instruments can inspect the process.
    // Signed with the Mac's local identity when it has one: the same signing identity on every build. Keychain items
    // still ask again after an update (without a Team ID macOS ties them to the exact code); a Developer ID
    // fixes that.
    let identity = local_signing_identity();
    let mut sign = Command::new("codesign");
    sign.args(["--force", "--sign", identity.as_deref().unwrap_or("-")]);
    if !release {
        let ent = profile_dir.join("purowser-debug.entitlements");
        std::fs::write(&ent, DEBUG_ENTITLEMENTS).map_err(|e| e.to_string())?;
        sign.arg("--entitlements").arg(&ent);
    }
    let ok = sign.arg(&app).output().is_ok_and(|o| o.status.success());
    if !ok {
        return Err("codesign failed".into());
    }
    Ok(app)
}

/// The local code-signing identity's name, when this Mac has a valid one (self-signed, made for this Mac only;
/// `PUROWSER_SIGN_IDENTITY` names another, `-` forces ad-hoc).
fn local_signing_identity() -> Option<String> {
    const NAME: &str = "Purowser Local Signing";
    if let Ok(name) = std::env::var("PUROWSER_SIGN_IDENTITY") {
        return (name != "-").then_some(name);
    }
    let out = Command::new("security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .contains(&format!("\"{NAME}\""))
        .then(|| NAME.to_string())
}

/// Integration tests (IT-1xx): bundle with test hooks, then run the ignored `it` tests serially (Cocoa main-thread
/// constraint). Extra arguments are passed to the test binary (e.g. a name filter).
fn it(extra: &[String]) -> Result<(), String> {
    let app = bundle(false, true)?;
    let mut args = vec![
        "test",
        "-p",
        "pw-stress",
        "--test",
        "it",
        "--",
        "--ignored",
        "--test-threads=1",
    ];
    args.extend(extra.iter().map(String::as_str));
    let ok = Command::new("cargo")
        .args(&args)
        .env("PUROWSER_APP", &app)
        // Every app, host and daemon the tests start keeps the key for sealed passwords in its test profile: tests
        // never make or read a real Keychain item.
        .env("PUROWSER_TEST_KEYS", "1")
        .current_dir(root())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err("integration tests failed".into())
    }
}

/// G1-02: no blocking file / network IO in the UI crate outside the modules that own it (writer threads, test
/// hooks). Any other use needs an `io-ok:` comment with the reason on the line above.
/// Regenerates `schema/protocol.json` from the `pw-protocol` types (`check` fails while it is stale).
fn schema() -> Result<(), String> {
    let status = Command::new(env!("CARGO"))
        .args([
            "test",
            "-q",
            "-p",
            "pw-protocol",
            "--test",
            "protocol",
            "committed_",
        ])
        .env("PW_UPDATE_SCHEMA", "1")
        .current_dir(root())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("schema generation failed".into());
    }
    println!("{}", root().join("schema/protocol.json").display());
    println!("{}", root().join("docs/reference/protocol.md").display());
    Ok(())
}

fn lint() -> Result<(), String> {
    const IO: &[&str] = &[
        "std::fs",
        "std::net",
        "File::",
        "OpenOptions",
        "TcpStream",
        "UnixListener",
        "UnixStream",
    ];
    // Files whose IO runs on dedicated threads or only in test builds.
    const OWNERS: &[&str] = &[
        "log.rs",
        "persist.rs",
        "hooks.rs",
        "control.rs",
        "notes.rs",
        "workflows.rs",
        // Spawned workflow runs: read once at start, written from control and run threads.
        "batches.rs",
        // Control connection threads; the GUI's approval writes its small grants file on the user's click.
        "credentials.rs",
        "passwords.rs",
        // The key for sealed passwords: read off the main thread; files only in test builds' stand-in.
        "secret_key.rs",
        // The user's approvals: read on control threads; the window writes its small file on the user's click.
        "approvals.rs",
        "journal.rs",
    ];
    let dir = root().join("crates/pw-macos/src");
    let mut problems = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        if !name.ends_with(".rs") || OWNERS.contains(&name.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut prev = "";
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("mod tests") {
                break;
            }
            let code = line.split("//").next().unwrap_or("");
            if IO.iter().any(|p| code.contains(p))
                && !prev.contains("io-ok:")
                && !line.contains("io-ok:")
            {
                problems.push(format!("{name}:{}: {}", n + 1, line.trim()));
            }
            prev = line;
        }
    }
    if !problems.is_empty() {
        return Err(format!(
            "G1-02: file/network IO in UI code (add `// io-ok: <reason>` if it is intentional):\n{}",
            problems.join("\n")
        ));
    }
    agent_facing_words()
}

/// G2-06: agents never read CDP / Web Inspector vocabulary: not in error messages (the string literals of an
/// `RpcError::new` and the lines after it) of the browser, the daemon and the MCP server.
fn agent_facing_words() -> Result<(), String> {
    const BANNED: &[&str] = &[
        "CDP",
        "DevTools",
        "devtools",
        "Inspector",
        "inspector",
        "Runtime.",
        "DOM.",
    ];
    let mut problems = Vec::new();
    for dir in [
        "crates/pw-macos/src",
        "crates/pw-daemon/src",
        "crates/pw-mcp/src",
    ] {
        let entries = std::fs::read_dir(root().join(dir)).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let lines: Vec<&str> = text.lines().collect();
            for (n, line) in lines.iter().enumerate() {
                if !line.contains("RpcError::new(") {
                    continue;
                }
                for (k, l) in lines.iter().enumerate().skip(n).take(4) {
                    // Only what is inside quotes is shown to an agent.
                    let quoted: String = l
                        .split('"')
                        .skip(1)
                        .step_by(2)
                        .collect::<Vec<_>>()
                        .join(" ");
                    if let Some(w) = BANNED.iter().find(|w| quoted.contains(*w)) {
                        problems.push(format!("{}:{}: `{w}`: {}", path.display(), k + 1, l.trim()));
                    }
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        problems.sort();
        problems.dedup();
        Err(format!(
            "G2-06: CDP / Inspector vocabulary in an agent-facing error:\n{}",
            problems.join("\n")
        ))
    }
}

/// Stress scenarios (ST-xx): hook-enabled bundle + release-built runner. `cargo xtask stress ST-01 ST-09` or `all`.
fn stress(ids: &[String]) -> Result<(), String> {
    // Thresholds are judged on an optimized build.
    let app = bundle_profile(false, true, true)?;
    let mut args = vec!["run", "-q", "--release", "-p", "pw-stress", "--"];
    args.extend(ids.iter().map(String::as_str));
    let ok = Command::new("cargo")
        .args(&args)
        .env("PUROWSER_APP", &app)
        .current_dir(root())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err("stress scenarios failed".into())
    }
}

/// Runs the binary inside the bundle directly so logs reach the terminal. Running from the bundle path keeps the
/// bundle id, Info.plist and ATS settings in effect.
fn run(app: &Path, args: &[String]) -> Result<(), String> {
    let status = Command::new(app.join("Contents/MacOS/purowser"))
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("purowser exited with {status}"))
    }
}

/// A value from the selected language pack (`PUROWSER_LOCALE`, default `en`), escaped for the plist.
fn localized(key: &str) -> String {
    let locale = std::env::var("PUROWSER_LOCALE").unwrap_or_else(|_| "en".into());
    let read =
        |l: &str| std::fs::read_to_string(root().join("locales").join(format!("{l}.lang"))).ok();
    let find = |text: String| {
        text.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    read(&locale)
        .and_then(find)
        .or_else(|| read("en").and_then(find))
        .unwrap_or_default()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn info_plist() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let camera = localized("permission.camera_usage");
    let microphone = localized("permission.microphone_usage");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
    <key>CFBundleName</key><string>Purowser</string>
    <key>CFBundleDisplayName</key><string>Purowser</string>
    <key>CFBundleExecutable</key><string>purowser</string>
    <key>CFBundleIconFile</key><string>Purowser</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSPrincipalClass</key><string>PWApplication</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSCameraUsageDescription</key><string>{camera}</string>
    <key>NSMicrophoneUsageDescription</key><string>{microphone}</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
    <key>NSAppTransportSecurity</key>
    <dict>
        <key>NSAllowsArbitraryLoadsInWebContent</key><true/>
    </dict>
</dict>
</plist>
"#
    )
}

const DEBUG_ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
"#;

/// WebKit keeps each profile's site data outside the profile, in `~/Library/WebKit/<bundle id>/WebsiteDataStore/<id>`.
/// Stores whose profile is gone (old test runs, profiles deleted by hand) stay there for ever: this lists them, and
/// with `--delete` removes them. Stores of profiles that exist (`datastore.id` under
/// `~/Library/Application Support/Purowser`, sessions included) are always kept. Refuses while Purowser runs.
fn clean_stores(delete: bool) -> Result<(), String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
    let stores = home.join(format!("Library/WebKit/{BUNDLE_ID}/WebsiteDataStore"));
    let support = home.join("Library/Application Support/Purowser");
    let mut keep = std::collections::HashSet::new();
    let mut dirs = vec![support.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.file_name().is_some_and(|n| n == "datastore.id")
                && let Ok(id) = std::fs::read_to_string(&path)
            {
                keep.insert(id.trim().to_ascii_lowercase());
            }
        }
    }
    let mut orphans = Vec::new();
    let mut bytes = 0u64;
    for entry in std::fs::read_dir(&stores).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if keep.contains(&name) {
            continue;
        }
        bytes += dir_size(&entry.path());
        orphans.push(entry.path());
    }
    println!(
        "{} store(s) in use (kept), {} orphaned ({:.1} MB) in {}",
        keep.len(),
        orphans.len(),
        bytes as f64 / 1e6,
        stores.display()
    );
    if !delete {
        println!(
            "nothing deleted; run `cargo xtask clean-stores --delete` to remove the orphaned ones"
        );
        return Ok(());
    }
    let running = Command::new("pgrep")
        .args(["-f", "Purowser.app/Contents/MacOS/purowser"])
        .output()
        .is_ok_and(|o| !o.stdout.is_empty());
    if running {
        return Err("Purowser is running; quit it (and its sessions) first".into());
    }
    for dir in &orphans {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    println!("removed {} orphaned store(s)", orphans.len());
    Ok(())
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        total += if meta.is_dir() {
            dir_size(&entry.path())
        } else {
            meta.len()
        };
    }
    total
}

//! Project tasks: `cargo xtask <command>`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

mod font_service;
mod power;
mod sweep;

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
    let command = args.first().map(String::as_str);
    let result = match command {
        Some("check") => check(),
        Some("bundle") => bundle(release, hooks).map(|app| println!("{}", app.display())),
        Some("run") => bundle(release, hooks).and_then(|app| run(&app, &passthrough)),
        Some("it") => it(&passthrough),
        Some("lint") => lint(),
        Some("schema") => schema(),
        Some("docs") => docs(args.iter().any(|a| a == "--serve")),
        Some("skill") => skill(),
        Some("stress") => stress(&args[1..]),
        Some("clean-stores") => clean_stores(args.iter().any(|a| a == "--delete")),
        Some("sweep") => sweep::command(&args[1..]),
        Some("assistant-pi") => assistant_pi(),
        Some("dist") => dist(args.iter().any(|a| a == "--local")),
        Some("appcast") => appcast(&args[1..]),
        _ => Err("usage: cargo xtask <check | assistant-pi | bundle [--release] [--hooks] | run [--release] [--hooks] [-- args] | it [-- test filter] | schema | skill | docs [--serve] | clean-stores [--delete] | sweep [--delete] [--days N] | dist [--local] | appcast <dmg> --url <its address> [--ed-key-file <file>]>".into()),
    };
    // What earlier builds left in `target/` and no configuration uses any more goes after the commands that build.
    if result.is_ok()
        && matches!(
            command,
            Some("check" | "bundle" | "run" | "it" | "stress" | "schema" | "dist")
        )
    {
        sweep::after_command();
    }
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

/// `cargo` in the repository, without what `cargo xtask` (a `cargo run`) set for xtask itself. A build script that
/// reads one of those (`ring`'s reads `CARGO_MANIFEST_DIR` and `CARGO_PKG_NAME`) would otherwise see them change
/// between a build from xtask and one from a shell, and every switch would build it, and all that depends on it, again.
fn cargo_command() -> Command {
    let mut command = Command::new("cargo");
    for (key, _) in std::env::vars_os() {
        let Some(key) = key.to_str() else { continue };
        if key == "CARGO"
            || key.starts_with("CARGO_PKG_")
            || matches!(
                key,
                "CARGO_MANIFEST_DIR"
                    | "CARGO_MANIFEST_PATH"
                    | "CARGO_CRATE_NAME"
                    | "CARGO_BIN_NAME"
                    | "CARGO_PRIMARY_PACKAGE"
                    | "CARGO_RUSTC_CURRENT_DIR"
            )
        {
            command.env_remove(key);
        }
    }
    command.current_dir(root());
    command
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let ok = cargo_command()
        .args(args)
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
    run("node", &["build.mjs"])?;
    run("node", &["rich.mjs"])
}

/// The skill (`.agents/skills/purowser/SKILL.md`) is kept in one place and shipped in both SDK packages: this copies
/// it there. The SDKs' tests fail while a copy is stale.
fn skill() -> Result<(), String> {
    let from = root().join(".agents/skills/purowser/SKILL.md");
    for to in [
        "sdk/python/purowser/skills/purowser/SKILL.md",
        "sdk/typescript/skills/purowser/SKILL.md",
    ] {
        let to = root().join(to);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("{}", to.display());
    }
    Ok(())
}

/// fmt + clippy + tests + cargo-deny. Must pass before every commit.
fn check() -> Result<(), String> {
    // Each step: its name, cargo's arguments, and the configuration a step that builds is recorded as (`sweep`).
    let steps: &[(&str, &[&str], Option<&str>)] = &[
        ("fmt", &["fmt", "--all", "--check"], None),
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
            Some("clippy"),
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
            Some("clippy-test-hooks"),
        ),
        ("test", &["test", "--workspace", "--quiet"], Some("test")),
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
            None,
        ),
    ];
    eprintln!("==> lint");
    lint()?;
    for (name, args, records) in steps {
        eprintln!("==> {name}");
        let done = match records {
            None => cargo(args),
            // Tests: built first (recorded), then run.
            Some(config) if args[0] == "test" => {
                let build: Vec<&str> = args.iter().copied().chain(["--no-run"]).collect();
                sweep::cargo_recorded(config, &build).and_then(|()| cargo(args))
            }
            Some(config) => sweep::cargo_recorded(config, args),
        };
        done.map_err(|_| format!("check: {name} failed"))?;
    }
    sdk_tests()?;
    eprintln!("xtask check: ok");
    Ok(())
}

/// The SDKs' tests that need no browser: the Python client's (stdlib `unittest`, the generated sync client and the
/// skill's copy current; the framework integrations where their frameworks are installed) and, where Node 22.6 or
/// newer is installed, the TypeScript client's (its transport, the MCP command, the Pi extension).
fn sdk_tests() -> Result<(), String> {
    eprintln!("==> sdk (python)");
    let python = root().join("sdk/python");
    let ok = Command::new("python3")
        .args([
            "-I",
            "-m",
            "unittest",
            "discover",
            "-q",
            "-s",
            "tests",
            "-p",
            "test_*.py",
        ])
        .current_dir(&python)
        .status()
        .map_err(|e| format!("python3: {e}"))?
        .success();
    if !ok {
        return Err("check: sdk (python) failed".into());
    }
    let node = Command::new("node").arg("--version").output();
    let modern = node.as_ref().is_ok_and(|o| {
        let v = String::from_utf8_lossy(&o.stdout);
        let mut parts = v
            .trim()
            .trim_start_matches('v')
            .split('.')
            .map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        major > 22 || (major == 22 && minor >= 6)
    });
    if !modern {
        eprintln!("==> sdk (typescript): skipped, no Node 22.6+");
        return Ok(());
    }
    eprintln!("==> sdk (typescript)");
    let ts = root().join("sdk/typescript");
    let ok = Command::new("node")
        .args([
            "--experimental-strip-types",
            "--no-warnings",
            "--test",
            "test/transport.test.ts",
            "test/mcp.test.ts",
            "test/pi.test.ts",
        ])
        .current_dir(&ts)
        .status()
        .map_err(|e| format!("node: {e}"))?
        .success();
    if !ok {
        return Err("check: sdk (typescript) failed".into());
    }
    Ok(())
}

const BUNDLE_ID: &str = "dev.purowser.Purowser";

/// The build of the bundle's programs: the app, the session daemon (which starts hosts from the app binary next to
/// it), the `pw` CLI and the MCP server (both start the daemon next to them when needed), and the script worker the
/// app starts.
const BUILD_PROGRAMS: [&str; 11] = [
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
/// The files it makes.
const PROGRAMS: [&str; 5] = [
    "purowser",
    "purowserd",
    "pw",
    "purowser-mcp",
    "purowser-script",
];

/// Builds `target/<profile>/Purowser.app` (always develop through the bundle).
/// `optimized` + `hooks` builds the `profiling` profile (release optimizations, test hooks; never shipped).
fn bundle(release: bool, hooks: bool) -> Result<PathBuf, String> {
    bundle_profile(release, hooks, false)
}

fn bundle_profile(release: bool, hooks: bool, optimized: bool) -> Result<PathBuf, String> {
    if release && hooks {
        return Err("test hooks are never built into release bundles".into());
    }
    let profiling = optimized && hooks;
    let mut args = BUILD_PROGRAMS.to_vec();
    if release {
        args.push("--release");
    }
    if profiling {
        args.extend(["--profile", "profiling"]);
    }
    if hooks {
        args.extend(["--features", "pw-macos/test-hooks"]);
    }
    let profile = if release {
        "release"
    } else if profiling {
        "profiling"
    } else {
        "debug"
    };
    let hooked = if hooks { "-hooks" } else { "" };
    sweep::cargo_recorded(&format!("bundle-{profile}{hooked}"), &args)?;
    let profile_dir = root().join("target").join(profile);
    let app = profile_dir.join("Purowser.app");
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).map_err(|e| e.to_string())?;
    // Only a `dist` build carries the updater: one left by an earlier `dist` in this folder goes.
    let _ = std::fs::remove_dir_all(app.join("Contents/Frameworks"));
    let _ = std::fs::remove_file(app.join("Contents/Resources/Sparkle-LICENSE.txt"));
    for bin in PROGRAMS {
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

/// The other kind of Mac: Intel, seen from Apple silicon.
const OTHER_MAC: &str = if cfg!(target_arch = "aarch64") {
    "x86_64-apple-darwin"
} else {
    "aarch64-apple-darwin"
};

/// Makes the bundle run on both kinds of Mac: its programs are built for the other kind too, and each pair is joined
/// in one file. Before signing, which then covers both.
fn add_other_mac(app: &Path) -> Result<(), String> {
    let mut args = BUILD_PROGRAMS.to_vec();
    args.extend(["--release", "--target", OTHER_MAC]);
    sweep::cargo_recorded(&format!("bundle-release-{OTHER_MAC}"), &args)
        .map_err(|e| format!("{e}\n(the target: rustup target add {OTHER_MAC})"))?;
    let built = root().join("target").join(OTHER_MAC).join("release");
    for bin in PROGRAMS {
        let ours = app.join("Contents/MacOS").join(bin);
        let both = app.join("Contents/MacOS").join(format!("{bin}.both"));
        tool(
            "lipo",
            &[
                "-create",
                &ours.to_string_lossy(),
                &built.join(bin).to_string_lossy(),
                "-output",
                &both.to_string_lossy(),
            ],
        )?;
        std::fs::rename(&both, &ours).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What the distributed app may do under the hardened runtime: the camera and the microphone, for the sites the user
/// lets use them. Nothing else: WebKit's processes are the system's, and the script runner interprets (no JIT).
const DIST_ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>com.apple.security.device.camera</key><true/>
<key>com.apple.security.device.audio-input</key><true/>
</dict></plist>
"#;

/// Where the provisioning profile from the developer account goes (`PUROWSER_PROVISIONING_PROFILE` names another). With
/// it, the app carries the passkeys entitlement for web browsers; without it, none (the entitlement without its
/// profile stops the app from launching).
const PROFILE_PATH: &str = "signing/Purowser.provisionprofile";
const PASSKEYS_ENTITLEMENT: &str = "com.apple.developer.web-browser.public-key-credential";

/// The provisioning profile to embed, if there is one; refused if it doesn't grant the passkeys entitlement.
fn provisioning_profile() -> Result<Option<PathBuf>, String> {
    let path = std::env::var("PUROWSER_PROVISIONING_PROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root().join(PROFILE_PATH));
    if !path.exists() {
        return Ok(None);
    }
    let decoded = tool("security", &["cms", "-D", "-i", &path.to_string_lossy()])?;
    if !decoded.contains(PASSKEYS_ENTITLEMENT) {
        return Err(format!(
            "{} doesn't grant {PASSKEYS_ENTITLEMENT}: make the profile from the App ID that has the capability",
            path.display()
        ));
    }
    Ok(Some(path))
}

/// The team ID from a Developer ID identity's name ("Developer ID Application: Name (TEAMID)").
fn team_id(identity: &str) -> Option<String> {
    let id = identity.rsplit_once('(')?.1.strip_suffix(')')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_string())
}

/// The notarization credentials' name in the keychain (`xcrun notarytool store-credentials purowser-notary`).
const NOTARY_PROFILE: &str = "purowser-notary";

/// The updater (Sparkle 2), in `dist` builds only: its release, pinned by its SHA-256.
const SPARKLE_VERSION: &str = "2.11.0";
const SPARKLE_SHA256: &str = "34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e";
/// Where an installed copy looks for a newer one: the feed of the product's latest release.
const FEED_URL: &str = "https://github.com/purowser/purowser/releases/latest/download/appcast.xml";
/// The Keychain account the update signing key was made under (`generate_keys --account purowser`).
const UPDATE_KEY_ACCOUNT: &str = "purowser";
/// The public half of the key updates are signed with (its private half is in the maintainer's keychain).
const UPDATE_PUBLIC_KEY: &str = "PxKXFqJuHzqbLbNx8oKuXaA6cQhco7hvQp0VZUfdzoo=";

/// The pinned Sparkle release, unpacked in `target/sparkle-<version>` (downloaded once, its checksum checked).
fn sparkle() -> Result<PathBuf, String> {
    let dir = root()
        .join("target")
        .join(format!("sparkle-{SPARKLE_VERSION}"));
    if dir.join("Sparkle.framework").exists() && dir.join("bin/sign_update").exists() {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let archive = dir.join(format!("Sparkle-{SPARKLE_VERSION}.tar.xz"));
    let url = format!(
        "https://github.com/sparkle-project/Sparkle/releases/download/{SPARKLE_VERSION}/Sparkle-{SPARKLE_VERSION}.tar.xz"
    );
    tool("curl", &["-fsSL", "-o", &archive.to_string_lossy(), &url])?;
    let sum = tool("shasum", &["-a", "256", &archive.to_string_lossy()])?;
    if !sum.starts_with(SPARKLE_SHA256) {
        let _ = std::fs::remove_file(&archive);
        return Err(format!(
            "Sparkle {SPARKLE_VERSION}: checksum mismatch ({sum})"
        ));
    }
    tool(
        "tar",
        &[
            "-xf",
            &archive.to_string_lossy(),
            "-C",
            &dir.to_string_lossy(),
        ],
    )?;
    let _ = std::fs::remove_file(&archive);
    Ok(dir)
}

/// Puts the updater in a `dist` bundle: Sparkle's framework (without its XPC services, which only a sandboxed app
/// needs), and the feed, the public key, the build number and automatic checks in Info.plist. `PUROWSER_FEED_URL`,
/// `PUROWSER_UPDATE_PUBLIC_KEY` and `PUROWSER_BUILD_VERSION` override them (to try an update against a feed of one's
/// own).
fn add_updater(app: &Path) -> Result<PathBuf, String> {
    let sparkle = sparkle()?;
    let frameworks = app.join("Contents/Frameworks");
    std::fs::create_dir_all(&frameworks).map_err(|e| e.to_string())?;
    let framework = frameworks.join("Sparkle.framework");
    let _ = std::fs::remove_dir_all(&framework);
    // ditto keeps the framework's symbolic links.
    tool(
        "ditto",
        &[
            &sparkle.join("Sparkle.framework").to_string_lossy(),
            &framework.to_string_lossy(),
        ],
    )?;
    // Its licence (MIT) goes with it.
    std::fs::copy(
        sparkle.join("LICENSE"),
        app.join("Contents/Resources/Sparkle-LICENSE.txt"),
    )
    .map_err(|e| format!("Sparkle's licence: {e}"))?;
    for xpc in ["Versions/B/XPCServices", "XPCServices"] {
        let path = framework.join(xpc);
        if path.is_symlink() {
            let _ = std::fs::remove_file(&path);
        } else {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
    let env = |name: &str, default: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.to_string())
    };
    let plist = app
        .join("Contents/Info.plist")
        .to_string_lossy()
        .into_owned();
    let build = env("PUROWSER_BUILD_VERSION", pw_version::BUILD);
    for command in [
        format!("Set :CFBundleVersion {build}"),
        format!(
            "Add :SUFeedURL string {}",
            env("PUROWSER_FEED_URL", FEED_URL)
        ),
        format!(
            "Add :SUPublicEDKey string {}",
            env("PUROWSER_UPDATE_PUBLIC_KEY", UPDATE_PUBLIC_KEY)
        ),
        "Add :SUEnableAutomaticChecks bool true".to_string(),
        "Add :SUAutomaticallyUpdate bool false".to_string(),
    ] {
        tool("/usr/libexec/PlistBuddy", &["-c", &command, &plist])?;
    }
    Ok(framework)
}

/// An appcast for one update: `dist`'s DMG at `url`, signed with the update key (the keychain's, or `--ed-key-file`),
/// as `target/release/appcast.xml`, the file a release carries next to the DMG.
fn appcast(args: &[String]) -> Result<(), String> {
    let mut dmg = None;
    let mut url = None;
    let mut key_file = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--url" => url = it.next().cloned(),
            "--ed-key-file" => key_file = it.next().cloned(),
            other => dmg = Some(other.to_string()),
        }
    }
    let (Some(dmg), Some(url)) = (dmg, url) else {
        return Err(
            "usage: cargo xtask appcast <dmg> --url <its address> [--ed-key-file <file>]".into(),
        );
    };
    let sparkle = sparkle()?;
    let mut sign = vec![dmg.as_str()];
    match &key_file {
        Some(k) => sign.extend(["--ed-key-file", k.as_str()]),
        // The update key is kept in the login Keychain under its own account (`generate_keys --account`), not
        // the tool's default one.
        None => sign.extend(["--account", UPDATE_KEY_ACCOUNT]),
    }
    let attributes = tool(&sparkle.join("bin/sign_update").to_string_lossy(), &sign)?;
    let attributes = attributes.trim();
    if !attributes.contains("sparkle:edSignature=") {
        return Err(format!("sign_update: {attributes}"));
    }
    let build = std::env::var("PUROWSER_BUILD_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| pw_version::BUILD.to_string());
    let short = pw_version::VERSION;
    let date = tool("date", &["-u", "+%a, %d %b %Y %H:%M:%S +0000"])?;
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Purowser</title>
    <item>
      <title>Purowser {short}</title>
      <pubDate>{date}</pubDate>
      <sparkle:version>{build}</sparkle:version>
      <sparkle:shortVersionString>{short}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>14.0</sparkle:minimumSystemVersion>
      <enclosure url="{url}" type="application/octet-stream" {attributes}/>
    </item>
  </channel>
</rss>
"#,
        date = date.trim(),
        url = url.replace('&', "&amp;"),
    );
    let out = Path::new(&dmg)
        .parent()
        .unwrap_or(Path::new("."))
        .join("appcast.xml");
    std::fs::write(&out, xml).map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}

/// The Developer ID Application identity's name (`PUROWSER_DIST_IDENTITY` names another).
fn developer_id_identity() -> Option<String> {
    if let Ok(name) = std::env::var("PUROWSER_DIST_IDENTITY") {
        return Some(name);
    }
    let out = Command::new("security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| {
        let name = l.split('"').nth(1)?;
        name.starts_with("Developer ID Application:")
            .then(|| name.to_string())
    })
}

/// Runs a tool, its output shown; an error names it.
fn tool(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("{program} {} failed:\n{text}", args.join(" ")))
    }
}

/// The app as it is given to people: the release bundle, for Apple silicon and Intel in one, signed with the
/// Developer ID (inside out, hardened runtime, a secure timestamp), in a signed DMG with a link to Applications,
/// notarized by Apple and stapled, then checked as Gatekeeper would. `--local`: signed with this Mac's own identity
/// and not notarized (to try the packaging).
fn dist(local: bool) -> Result<(), String> {
    let identity = if local {
        local_signing_identity().ok_or("no local signing identity on this Mac")?
    } else {
        developer_id_identity().ok_or(
            "no Developer ID Application identity in the keychain: make one in Xcode → Settings → Accounts → \
             Manage Certificates (or name one with PUROWSER_DIST_IDENTITY)",
        )?
    };
    let app = bundle(true, false)?;
    add_other_mac(&app)?;
    let release = app.parent().ok_or("no release folder")?.to_path_buf();
    let ent = release.join("purowser-dist.entitlements");
    // Passkeys: the profile goes inside the app, and its entitlements with the team's identifiers join ours.
    let profile = if local { None } else { provisioning_profile()? };
    let entitlements = match &profile {
        None => DIST_ENTITLEMENTS.to_string(),
        Some(path) => {
            let team = team_id(&identity).ok_or("no team ID in the signing identity's name")?;
            std::fs::copy(path, app.join("Contents/embedded.provisionprofile"))
                .map_err(|e| e.to_string())?;
            println!("embedded {} (passkeys)", path.display());
            DIST_ENTITLEMENTS.replace(
                "</dict></plist>",
                &format!(
                    "<key>com.apple.application-identifier</key><string>{team}.{BUNDLE_ID}</string>\n\
                     <key>com.apple.developer.team-identifier</key><string>{team}</string>\n\
                     <key>{PASSKEYS_ENTITLEMENT}</key><true/>\n</dict></plist>"
                ),
            )
        }
    };
    std::fs::write(&ent, entitlements).map_err(|e| e.to_string())?;
    let ent = ent.to_string_lossy().into_owned();
    let sign = |path: &Path, entitlements: Option<&str>| -> Result<(), String> {
        let path = path.to_string_lossy();
        let mut args = vec![
            "--force",
            "--options",
            "runtime",
            "--sign",
            identity.as_str(),
        ];
        // A secure timestamp comes from Apple, for a Developer ID only.
        if !local {
            args.push("--timestamp");
        }
        if let Some(e) = entitlements {
            args.extend(["--entitlements", e]);
        }
        args.push(&path);
        tool("codesign", &args).map(|_| ())
    };
    // Inside out: the updater's nested code, then its framework (as its documentation orders), the helpers, then
    // the app (its main executable with it).
    let framework = add_updater(&app)?;
    for nested in ["Versions/B/Autoupdate", "Versions/B/Updater.app"] {
        sign(&framework.join(nested), None)?;
    }
    sign(&framework, None)?;
    for helper in ["purowserd", "pw", "purowser-mcp", "purowser-script"] {
        sign(&app.join("Contents/MacOS").join(helper), None)?;
    }
    sign(&app, Some(&ent))?;
    tool(
        "codesign",
        &["--verify", "--deep", "--strict", &app.to_string_lossy()],
    )?;
    println!("signed {} with {identity}", app.display());

    // The DMG: the app and a link to Applications.
    let version = pw_version::VERSION;
    let staging = release.join("dmg");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    tool(
        "ditto",
        &[
            &app.to_string_lossy(),
            &staging.join("Purowser.app").to_string_lossy(),
        ],
    )?;
    std::os::unix::fs::symlink("/Applications", staging.join("Applications"))
        .map_err(|e| e.to_string())?;
    let dmg = release.join(format!("Purowser-{version}.dmg"));
    let _ = std::fs::remove_file(&dmg);
    tool(
        "hdiutil",
        &[
            "create",
            "-volname",
            "Purowser",
            "-srcfolder",
            &staging.to_string_lossy(),
            "-format",
            "UDZO",
            &dmg.to_string_lossy(),
        ],
    )?;
    let _ = std::fs::remove_dir_all(&staging);
    let dmg_s = dmg.to_string_lossy().into_owned();
    let mut args = vec!["--force", "--sign", identity.as_str()];
    if !local {
        args.push("--timestamp");
    }
    args.push(&dmg_s);
    tool("codesign", &args)?;
    if local {
        println!("{dmg_s} (signed locally, not notarized)");
        return Ok(());
    }
    // A Developer ID build to try out here (an update against a feed of one's own): signed, not sent to Apple.
    if std::env::var_os("PUROWSER_DIST_NO_NOTARIZE").is_some() {
        println!("{dmg_s} (signed with the Developer ID, not notarized)");
        return Ok(());
    }

    // Notarized: Apple checks it, the ticket is stapled to the DMG, Gatekeeper is asked.
    println!("notarizing (this waits for Apple)…");
    let out = tool(
        "xcrun",
        &[
            "notarytool",
            "submit",
            &dmg_s,
            "--keychain-profile",
            NOTARY_PROFILE,
            "--wait",
        ],
    )
    .map_err(|e| {
        format!(
            "{e}\n(the credentials: xcrun notarytool store-credentials {NOTARY_PROFILE} --apple-id … --team-id …)"
        )
    })?;
    if !out.contains("status: Accepted") {
        let id = out
            .lines()
            .find_map(|l| l.trim().strip_prefix("id: "))
            .unwrap_or("<id>");
        return Err(format!(
            "notarization didn't pass:\n{out}\nwhy: xcrun notarytool log {id} --keychain-profile {NOTARY_PROFILE}"
        ));
    }
    tool("xcrun", &["stapler", "staple", &dmg_s])?;
    tool("xcrun", &["stapler", "validate", &dmg_s])?;
    let gate = tool(
        "spctl",
        &[
            "--assess",
            "--type",
            "open",
            "--context",
            "context:primary-signature",
            "--verbose=2",
            &dmg_s,
        ],
    )?;
    println!("{gate}{dmg_s} (notarized and stapled)");
    Ok(())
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

/// Keeps the Mac from going to sleep by itself for as long as this process lives: a test that runs across a sleep
/// fails by its timeouts, and a measured run is void. The system's own tool holds the assertion and leaves with us.
fn stay_awake() {
    if cfg!(target_os = "macos") {
        let _ = Command::new("caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// What of the Mac's own can fail a run that measures, as it is now.
fn mac_warnings() -> Vec<String> {
    font_service::warning()
        .map(String::from)
        .into_iter()
        .chain(power::warning())
        .collect()
}

/// Before a run that measures: the Mac stays awake for it, and a Mac whose own trouble would fail it is named first.
fn before_measuring() {
    for warning in mac_warnings() {
        eprintln!("xtask: warning: {warning}");
    }
    stay_awake();
}

/// What a measuring run that failed says: with the Mac's own trouble again, when it has one.
fn failed(what: &str) -> String {
    mac_warnings().iter().fold(what.into(), |said, warning| {
        format!("{said}\nxtask: {warning}")
    })
}

/// Integration tests (IT-1xx): bundle with test hooks, then run the ignored `it` tests serially (Cocoa main-thread
/// constraint). Extra arguments are passed to the test binary (e.g. a name filter).
fn it(extra: &[String]) -> Result<(), String> {
    before_measuring();
    let app = bundle(false, true)?;
    sweep::cargo_recorded(
        "it",
        &["test", "-p", "pw-stress", "--test", "it", "--no-run"],
    )?;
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
    let ok = cargo_command()
        .args(&args)
        .env("PUROWSER_APP", &app)
        // Every app, host and daemon the tests start keeps the key for sealed passwords in its test profile: tests
        // never make or read a real Keychain item.
        .env("PUROWSER_TEST_KEYS", "1")
        // Every app, host and daemon the tests start speaks English, whatever the Mac does (set it to see another
        // language pack, e.g. in the `chrome_looks` pictures).
        .env("PUROWSER_UI_LANG", ui_lang())
        .current_dir(root())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(failed("integration tests failed"))
    }
}

/// No blocking file / network IO in the UI crate outside the modules that own it (writer threads, test
/// hooks). Any other use needs an `io-ok:` comment with the reason on the line above.
/// Regenerates `schema/protocol.json` from the `pw-protocol` types (`check` fails while it is stale).
fn schema() -> Result<(), String> {
    // The tests that hold these files to the code write them when asked to.
    for (package, target) in [
        ("purowser-protocol", &["--test", "protocol"][..]),
        ("pw-mcp", &["--lib"][..]),
    ] {
        let mut args = vec!["test", "-q", "-p", package];
        args.extend(target);
        sweep::cargo_recorded("schema", &[&args[..], &["--no-run"]].concat())?;
        let status = cargo_command()
            .args(&args)
            .arg("committed_")
            .env("PW_UPDATE_SCHEMA", "1")
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("schema generation failed".into());
        }
    }
    for file in [
        "schema/protocol.json",
        "schema/mcp-tools.json",
        "docs/reference/protocol.md",
    ] {
        println!("{}", root().join(file).display());
    }
    Ok(())
}

/// The documentation site (`docs/site`): built under `target/docs`, with the Python tools its `requirements.txt` names
/// in an environment of their own there. `--serve` shows it at a local address afterwards.
fn docs(serve: bool) -> Result<(), String> {
    let site = root().join("docs/site");
    let work = root().join("target/docs");
    let venv = work.join("venv");
    let python = venv.join("bin/python");
    let run = |program: &Path, args: &[&std::ffi::OsStr]| -> Result<(), String> {
        let status = Command::new(program)
            .args(args)
            .status()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err("docs: failed".into())
        }
    };
    // Made again when the versions asked for change.
    let wanted =
        std::fs::read_to_string(site.join("requirements.txt")).map_err(|e| e.to_string())?;
    let made = venv.join("requirements.txt");
    if std::fs::read_to_string(&made).unwrap_or_default() != wanted {
        eprintln!("==> docs: the tools");
        run(
            Path::new("python3"),
            &[
                "-m".as_ref(),
                "venv".as_ref(),
                "--clear".as_ref(),
                venv.as_ref(),
            ],
        )?;
        run(
            &python,
            &[
                "-m".as_ref(),
                "pip".as_ref(),
                "install".as_ref(),
                "-q".as_ref(),
                "--disable-pip-version-check".as_ref(),
                "-r".as_ref(),
                site.join("requirements.txt").as_ref(),
            ],
        )?;
        std::fs::write(&made, &wanted).map_err(|e| e.to_string())?;
    }
    eprintln!("==> docs: the site");
    run(&python, &["-B".as_ref(), site.join("build.py").as_ref()])?;
    run(&python, &["-B".as_ref(), site.join("check.py").as_ref()])?;
    if serve {
        println!("http://127.0.0.1:8123/docs/ (Control-C ends it)");
        run(
            &python,
            &[
                "-m".as_ref(),
                "http.server".as_ref(),
                "8123".as_ref(),
                "--bind".as_ref(),
                "127.0.0.1".as_ref(),
                "--directory".as_ref(),
                work.join("public").as_ref(),
            ],
        )?;
    }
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
            "file/network IO in UI code (add `// io-ok: <reason>` if it is intentional):\n{}",
            problems.join("\n")
        ));
    }
    agent_facing_words()
}

/// Agents never read CDP / Web Inspector vocabulary: not in error messages (the string literals of an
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
            "CDP / Inspector vocabulary in an agent-facing error:\n{}",
            problems.join("\n")
        ))
    }
}

/// Stress scenarios (ST-xx): hook-enabled bundle + release-built runner. `cargo xtask stress ST-01 ST-09` or `all`.
fn stress(ids: &[String]) -> Result<(), String> {
    before_measuring();
    // Thresholds are judged on an optimized build.
    let app = bundle_profile(false, true, true)?;
    sweep::cargo_recorded(
        "stress-runner",
        &[
            "build",
            "-q",
            "--release",
            "-p",
            "pw-stress",
            "--bin",
            "pw-stress",
        ],
    )?;
    let mut args = vec!["run", "-q", "--release", "-p", "pw-stress", "--"];
    args.extend(ids.iter().map(String::as_str));
    let ok = cargo_command()
        .args(&args)
        .env("PUROWSER_APP", &app)
        .env("PUROWSER_UI_LANG", ui_lang())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(failed("stress scenarios failed"))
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

/// The interface language test runs start apps in: `PUROWSER_UI_LANG` when set, else English.
fn ui_lang() -> String {
    std::env::var("PUROWSER_UI_LANG")
        .ok()
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| "en".into())
}

/// A value from the English pack, escaped for the plist. The bundle declares English only: what macOS itself shows
/// for the app (its menus' added items, the page engine's menu items, the camera and microphone prompts) stays in
/// English, and the pages' language stays the Mac's.
fn localized(key: &str) -> String {
    std::fs::read_to_string(root().join("locales/en.lang"))
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == key).then(|| v.trim().to_string())
            })
        })
        .unwrap_or_default()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn info_plist() -> String {
    let version = pw_version::VERSION;
    let build = pw_version::BUILD;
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
    <key>CFBundleVersion</key><string>{build}</string>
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
        <key>NSAllowsArbitraryLoads</key><true/>
    </dict>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key><string>Web site URL</string>
            <key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array>
            <key>CFBundleTypeRole</key><string>Viewer</string>
        </dict>
    </array>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Web page</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array><string>public.html</string><string>public.xhtml</string><string>com.apple.webarchive</string></array>
        </dict>
    </array>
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
/// Test runs note each store they make in a ledger (`~/Library/Caches/purowser-tests/stores.txt`) and remove it when
/// they end; a run that was killed leaves its store behind. This lists the stores, and with `--delete` removes those
/// the ledger names, and only those: a store no test run noted (the user's own profiles, wherever they are kept) is
/// never touched, only counted. Refuses while Purowser runs.
fn clean_stores(delete: bool) -> Result<(), String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
    let stores = home.join(format!("Library/WebKit/{BUNDLE_ID}/WebsiteDataStore"));
    let ledger_path = home.join("Library/Caches/purowser-tests/stores.txt");
    let ledger = std::fs::read_to_string(&ledger_path).unwrap_or_default();
    let names: Vec<String> = std::fs::read_dir(&stores)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let (left, kept) = sort_stores(&names, &ledger);
    let size = |names: &[String]| -> f64 {
        names.iter().map(|n| dir_size(&stores.join(n))).sum::<u64>() as f64 / 1e6
    };
    println!(
        "{} store(s) no test run made (kept, never touched; {:.1} MB), {} left by test runs ({:.1} MB) in {}",
        kept.len(),
        size(&kept),
        left.len(),
        size(&left),
        stores.display()
    );
    if !delete {
        println!(
            "nothing deleted; `cargo xtask clean-stores --delete` removes the ones test runs left"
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
    let removed = remove_left_stores(&stores, &left, &ledger_path)?;
    println!("removed {removed} store(s) left by test runs");
    Ok(())
}

/// Removes the stores test runs left (`left`, as `sort_stores` found them) and empties the ledger: it keeps only
/// what is still there to remove, nothing now.
fn remove_left_stores(stores: &Path, left: &[String], ledger_path: &Path) -> Result<usize, String> {
    for name in left {
        let dir = stores.join(name);
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let _ = std::fs::write(ledger_path, "");
    Ok(left.len())
}

/// The stores (`names`, their folders) a test run left, by the ledger (one id a line), and the rest.
fn sort_stores(names: &[String], ledger: &str) -> (Vec<String>, Vec<String>) {
    let noted: std::collections::HashSet<String> = ledger
        .lines()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| l.len() == 36 && l.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
        .collect();
    names
        .iter()
        .cloned()
        .partition(|n| noted.contains(&n.to_ascii_lowercase()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delete_removes_the_noted_stores_and_nothing_else() {
        let base = std::env::temp_dir().join(format!("xtask-stores-{}", std::process::id()));
        let stores = base.join("WebsiteDataStore");
        let test = "0f8a6c1e-3b2d-4e5f-9a7b-1c2d3e4f5a6b";
        let users = "11111111-2222-3333-4444-555555555555";
        for id in [test, users] {
            std::fs::create_dir_all(stores.join(id).join("LocalStorage")).unwrap();
            std::fs::write(stores.join(id).join("LocalStorage/data"), "x").unwrap();
        }
        let ledger = base.join("stores.txt");
        std::fs::write(&ledger, format!("{test}\n")).unwrap();
        let names: Vec<String> = [test, users].iter().map(|s| s.to_string()).collect();
        let (left, kept) = sort_stores(&names, &std::fs::read_to_string(&ledger).unwrap());
        assert_eq!(
            (left.clone(), kept),
            (vec![test.to_string()], vec![users.to_string()])
        );
        assert_eq!(remove_left_stores(&stores, &left, &ledger).unwrap(), 1);
        assert!(!stores.join(test).exists());
        assert!(
            stores.join(users).join("LocalStorage/data").exists(),
            "the user's store stays"
        );
        assert_eq!(std::fs::read_to_string(&ledger).unwrap(), "");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn clean_stores_removes_only_what_test_runs_noted() {
        let mine = "281d8d53-3379-4cdb-9f80-37e2ffe5f0e8".to_string();
        let test = "2D7D93EF-A9D3-4DED-B6F0-D1062CA0AE68".to_string();
        let names = vec![mine.clone(), test.clone(), "not-a-store".to_string()];
        // The ledger names the test store (in either case), a gone one, and a line that is no id.
        let ledger = "2d7d93ef-a9d3-4ded-b6f0-d1062ca0ae68\nffffffff-ffff-ffff-ffff-ffffffffffff\nrm -rf /\n";
        let (left, kept) = super::sort_stores(&names, ledger);
        assert_eq!(left, vec![test]);
        assert_eq!(kept, vec![mine, "not-a-store".to_string()]);
        // No ledger: nothing is a test run's.
        let (left, kept) = super::sort_stores(&names, "");
        assert!(left.is_empty());
        assert_eq!(kept.len(), 3);
    }
}

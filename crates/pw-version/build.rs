//! The version and the commit a build is made from: `PUROWSER_VERSION` (`0.1.0-20261221`), `PUROWSER_BUILD`
//! (`0.1.0.20261221`), `PUROWSER_COMMIT` (the commit's short id) and `PUROWSER_COMMIT_DATE` (its day). Outside a git
//! checkout the commit and its day are empty and both versions are the core alone.

use std::process::Command;

fn git(args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn main() {
    // A new commit (HEAD moves, or the branch it names does) builds this again; edits alone don't.
    let head = git(&["rev-parse", "--git-path", "HEAD"]);
    if !head.is_empty() {
        println!("cargo:rerun-if-changed={head}");
        let branch = git(&["symbolic-ref", "-q", "HEAD"]);
        if !branch.is_empty() {
            println!(
                "cargo:rerun-if-changed={}",
                git(&["rev-parse", "--git-path", &branch])
            );
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    let commit = git(&["rev-parse", "--short=7", "HEAD"]);
    // The commit's day in its own time zone: the same commit always gives the same version.
    let date = git(&["log", "-1", "--format=%cs"]);
    let core = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let day = date.replace('-', "");
    let (version, build) = if day.is_empty() {
        (core.clone(), core)
    } else {
        (format!("{core}-{day}"), format!("{core}.{day}"))
    };
    println!("cargo:rustc-env=PUROWSER_VERSION={version}");
    println!("cargo:rustc-env=PUROWSER_BUILD={build}");
    println!("cargo:rustc-env=PUROWSER_COMMIT={commit}");
    println!("cargo:rustc-env=PUROWSER_COMMIT_DATE={date}");
}

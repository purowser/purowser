//! The commit a build is made from, for About Purowser: `PUROWSER_COMMIT` (its short id) and `PUROWSER_COMMIT_DATE`
//! (its day). Empty outside a git checkout.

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
    let date = git(&["log", "-1", "--format=%cs"]);
    println!("cargo:rustc-env=PUROWSER_COMMIT={commit}");
    println!("cargo:rustc-env=PUROWSER_COMMIT_DATE={date}");
}

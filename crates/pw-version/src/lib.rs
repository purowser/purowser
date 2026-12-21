//! Purowser's version and the commit a build is made from.
//!
//! The version is the core number in the workspace's `Cargo.toml` and the day of the commit built: `0.1.0-20261221`;
//! a release's tag and title carry a `v` (`v0.1.0-20261221`). Outside a git checkout it is the core alone.

/// The version as people read it: About, the start log, the MCP server's info, the bundle's short version, the
/// DMG's name.
pub const VERSION: &str = env!("PUROWSER_VERSION");

/// The bundle's build number, the one the updater compares: the version with a dot for the hyphen
/// (`0.1.0.20261221`), since the updater's comparison ignores what follows a hyphen and would take two days of the
/// same core for one version.
pub const BUILD: &str = env!("PUROWSER_BUILD");

/// The commit's short id; empty outside a git checkout.
pub const COMMIT: &str = env!("PUROWSER_COMMIT");

/// The commit's day (`2026-12-21`); empty outside a git checkout.
pub const COMMIT_DATE: &str = env!("PUROWSER_COMMIT_DATE");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_the_core_and_the_commits_day() {
        let core = env!("CARGO_PKG_VERSION");
        let parts: Vec<&str> = core.split('.').collect();
        assert_eq!(parts.len(), 3, "{core}");
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()), "{core}");
        if COMMIT_DATE.is_empty() {
            assert_eq!((VERSION, BUILD), (core, core));
            return;
        }
        let day = COMMIT_DATE.replace('-', "");
        assert_eq!(day.len(), 8, "{COMMIT_DATE}");
        assert!(day.bytes().all(|b| b.is_ascii_digit()), "{COMMIT_DATE}");
        assert_eq!(VERSION, format!("{core}-{day}"));
        assert_eq!(BUILD, format!("{core}.{day}"));
        assert!(!COMMIT.is_empty());
    }
}

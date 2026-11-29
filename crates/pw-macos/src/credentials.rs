//! Credential vault (D-41, as amended by): sign-ins the browser types into pages for agents.
//!
//! - **An agent's own vault:** what it saves. Only that agent lists, fills or removes it, and using it needs no grant.
//! - **The agents' shared vault:** records with no owner. Every agent lists them; using one needs the user's leave
//!   for that agent and site. Only the user adds or removes them (the browser asks; a headless session is its agents').
//! - The user's saved passwords join only when the user shares them, with the shared vault's grants.
//! - The profile's `credentials.json` keeps each sign-in: its site, username and owner in plain text, its password
//!   sealed with the profile's key (`secret_key`, Storage) and bound to its owner, so a record whose
//!   owner is edited doesn't open. Changes rewrite the file under its lock, read again first.
//! - `credential-grants.json` keeps which agent may sign in where: written by the user, through the GUI's approval or
//!   `pw credential grant`; never by an agent through the protocol.
//!
//! Agents never see a password: `act.fill_credential` types it, only on a page of that site.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pw_core::sealed::{Sealed, Store, VAULT_FILE};
pub use pw_protocol::methods::CredentialVault as Vault;
use serde::{Deserialize, Serialize};

pub const GRANTS: &str = "credential-grants.json";

static PROFILE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// A sign-in an agent sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub site: String,
    pub username: String,
    pub vault: Vault,
}

impl Entry {
    /// Whether using it needs the user's leave for its site: all but the agent's own.
    pub fn needs_grant(&self) -> bool {
        self.vault != Vault::Own
    }
}

/// A sign-in as `credentials.json` keeps it.
#[derive(Serialize, Deserialize)]
struct Stored {
    site: String,
    username: String,
    /// The agent whose own it is; none for the shared vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sealed: Option<Sealed>,
}

impl Stored {
    fn is(&self, owner: Option<&str>, site: &str, username: &str) -> bool {
        self.owner.as_deref() == owner && self.site == site && self.username == username
    }
}

/// (agent, site) pairs the user allowed.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Grants {
    pub grants: Vec<(String, String)>,
}

pub fn open(profile: &Path) {
    *PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(profile.to_path_buf());
}

fn profile() -> Option<PathBuf> {
    PROFILE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn read<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    // Fsynced: a grant or a revocation must not come back after a crash or power loss.
    pw_core::session::write_file(
        path,
        &serde_json::to_vec_pretty(value).unwrap_or_default(),
        true,
    )
}

/// The vault's sign-ins as the file holds them (a damaged file reads as none; a change never replaces it).
fn stored(profile: &Path) -> Vec<Stored> {
    read(&profile.join(VAULT_FILE))
}

/// Rewrites the vault's file with `change` applied to what it holds now (under its lock).
fn rewrite(profile: &Path, change: impl FnOnce(&mut Vec<Stored>) -> bool) -> Result<(), String> {
    pw_core::sealed::rewrite(&profile.join(VAULT_FILE), |now| {
        let mut all: Vec<Stored> = match now {
            Some(bytes) => serde_json::from_slice(bytes)
                .map_err(|e| format!("{VAULT_FILE} is damaged ({e}); it is kept as it is"))?,
            None => Vec::new(),
        };
        Ok(change(&mut all).then(|| serde_json::to_vec_pretty(&all).expect("serializes")))
    })
}

/// The vault's sign-ins `agent` sees: its own first, then the agents' shared ones. Never another agent's.
pub fn list(agent: &str) -> Vec<Entry> {
    let Some(p) = profile() else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = stored(&p)
        .into_iter()
        .filter_map(|s| {
            let vault = match s.owner.as_deref() {
                Some(o) if o == agent => Vault::Own,
                Some(_) => return None,
                None => Vault::Agents,
            };
            Some(Entry {
                site: s.site,
                username: s.username,
                vault,
            })
        })
        .collect();
    out.sort_by_key(|e| e.vault != Vault::Own);
    out
}

/// Whether `owner`'s own vault (`None`: the shared one) has this sign-in.
pub fn has(owner: Option<&str>, site: &str, username: &str) -> bool {
    profile().is_some_and(|p| stored(&p).iter().any(|s| s.is(owner, site, username)))
}

/// Saves (or replaces) a sign-in for `site`: into `owner`'s own vault, or the agents' shared one (`None`). It may wait
/// on macOS's question for the key: called off the main thread.
pub fn add(owner: Option<&str>, site: &str, username: &str, password: &str) -> Result<(), String> {
    let p = profile().ok_or("no profile")?;
    let sealed = crate::secret_key::keyring(&p)
        .seal(Store::Vault, owner, site, username, password)
        .map_err(|e| e.to_string())?;
    rewrite(&p, |all| {
        match all.iter_mut().find(|e| e.is(owner, site, username)) {
            Some(e) => e.sealed = Some(sealed),
            None => all.push(Stored {
                site: site.to_string(),
                username: username.to_string(),
                owner: owner.map(str::to_string),
                sealed: Some(sealed),
            }),
        }
        true
    })
}

/// Removes a sign-in from `owner`'s own vault, or the agents' shared one (`None`).
pub fn remove(owner: Option<&str>, site: &str, username: &str) -> Result<(), String> {
    let p = profile().ok_or("no profile")?;
    let mut found = false;
    rewrite(&p, |all| {
        let before = all.len();
        all.retain(|e| !e.is(owner, site, username));
        found = all.len() != before;
        found
    })?;
    if found {
        Ok(())
    } else {
        Err(format!("no saved sign-in for {username} on {site}"))
    }
}

pub fn granted(agent: &str, site: &str) -> bool {
    profile().is_some_and(|p| {
        read::<Grants>(&p.join(GRANTS))
            .grants
            .iter()
            .any(|(a, s)| a == agent && s == site)
    })
}

/// Whether `agent` may sign in to `site` with a shared sign-in or the user's, as things stand: the user's `sign-in`
/// setting (D-42), else a grant. (`ask` without a grant: not yet; the first use asks.)
pub fn may_use_shared(agent: &str, site: &str) -> bool {
    use pw_core::approvals::{Answer, Approval};
    match crate::approvals::answer(Approval::SignIn) {
        Answer::Allow => true,
        Answer::Refuse => false,
        Answer::Ask => granted(agent, site),
    }
}

/// Lets `agent` sign in to `site`: the user's decision (the GUI's approval).
pub fn grant(agent: &str, site: &str) -> Result<(), String> {
    let p = profile().ok_or("no profile")?;
    let path = p.join(GRANTS);
    let mut g: Grants = read(&path);
    if !g.grants.iter().any(|(a, s)| a == agent && s == site) {
        g.grants.push((agent.to_string(), site.to_string()));
    }
    write(&path, &g).map_err(|e| e.to_string())
}

/// An agent's sign-ins: its own, the agents' shared ones, and, when the user shares theirs, their saved passwords
/// on the sites this agent may sign in to (a site it may not sign in to tells it nothing of the user's usernames). In
/// that order, which is also the order a username resolves in. Never a password.
pub fn pool(agent: &str) -> Vec<Entry> {
    let mut all = list(agent);
    if crate::passwords::shared() {
        for s in crate::passwords::list("") {
            if may_use_shared(agent, &s.site) {
                all.push(Entry {
                    site: s.site,
                    username: s.username,
                    vault: Vault::User,
                });
            }
        }
    }
    all
}

/// Whether the user shares saved passwords of `site` with agents (an agent then asks before it learns of them).
pub fn user_shares(site: &str) -> bool {
    crate::passwords::shared() && crate::passwords::list("").iter().any(|s| s.site == site)
}

/// The password the browser types for `agent`'s sign-in `e` (from its `pool`). It may wait on macOS's question for the
/// key: called off the main thread.
pub fn pool_password(agent: &str, e: &Entry) -> Result<String, String> {
    let owner = match e.vault {
        Vault::User => {
            return crate::passwords::password(&e.site, &e.username).map_err(|f| f.why);
        }
        Vault::Own => Some(agent),
        Vault::Agents => None,
    };
    let p = profile().ok_or("no profile")?;
    let s = stored(&p)
        .into_iter()
        .find(|s| s.is(owner, &e.site, &e.username))
        .ok_or_else(|| format!("no saved sign-in for {} on {}", e.username, e.site))?;
    let sealed = s
        .sealed
        .ok_or_else(|| format!("the password of {} on {} is missing", e.username, e.site))?;
    crate::secret_key::keyring(&p)
        .open(Store::Vault, owner, &e.site, &e.username, &sealed)
        .map_err(|e| e.to_string())
}

/// Whether a page at `page_site` may get `site`'s sign-in: the same site or one of its subdomains.
pub fn site_matches(page_site: &str, site: &str) -> bool {
    page_site == site || page_site.ends_with(&format!(".{site}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_ins_go_only_to_their_site() {
        assert!(site_matches("github.com", "github.com"));
        assert!(site_matches("gist.github.com", "github.com"));
        assert!(!site_matches("github.com.evil.example", "github.com"));
        assert!(!site_matches("notgithub.com", "github.com"));
    }
}

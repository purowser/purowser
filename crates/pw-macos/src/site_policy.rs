//! What agents may do on each site (D-49, `pw_core::site_policies`): allow, ask, read only or block.
//!
//! - The profile's `agent-site-policies.json`, written by the site panel and `pw site-policy`, read again whenever it
//!   changed.
//! - The host's `--site-policy <site>=<policy>` flags (a daemon's session), which win over the file.
//!
//! No protocol method writes them: agents never change them. The check itself is `control::site_check`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use pw_core::site_policies::{Entry, FILE, FLAG, Policy, SitePolicies, parse_flag};

struct Cache {
    warned: bool,
    profile: PathBuf,
    /// The file as last read, with its modification time then.
    read: Option<(Option<SystemTime>, SitePolicies)>,
    /// The last reading of the file that worked: what stays in force while it can't be read.
    good: Option<SitePolicies>,
    /// When the file's time was last looked at: at most once a second (navigations ask on the main thread).
    looked: Option<Instant>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub fn open(profile: &Path) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Cache {
        warned: false,
        profile: profile.to_path_buf(),
        read: None,
        good: None,
        looked: None,
    });
}

/// The host's `--site-policy` flags, as one set of sites (checked when the arguments were parsed).
fn flags() -> &'static SitePolicies {
    static FLAGS: OnceLock<SitePolicies> = OnceLock::new();
    FLAGS.get_or_init(|| {
        let mut out = SitePolicies::default();
        let mut args = std::env::args();
        while let Some(a) = args.next() {
            if a == FLAG
                && let Some(Ok((site, policy))) = args.next().map(|v| parse_flag(&v))
            {
                let _ = out.set(&site, Some(policy));
            }
        }
        out
    })
}

/// The user's file, read again when it changed.
fn file() -> SitePolicies {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(cache) = guard.as_mut() else {
        return SitePolicies::default();
    };
    if cache.read.is_none()
        || cache
            .looked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    {
        cache.looked = Some(Instant::now());
        let path = cache.profile.join(FILE);
        // io-ok: one file time at most once a second; the file (a few hundred bytes) read only when it changed.
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if cache.read.as_ref().is_none_or(|(t, _)| *t != mtime) {
            // io-ok: only when the file changed (see above).
            let read = match std::fs::read(&path).map(|b| SitePolicies::read_json(&b)) {
                Ok(Ok(p)) => Ok(p),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SitePolicies::default()),
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.to_string()),
            };
            let read = match read {
                Ok(p) => {
                    cache.good = Some(p.clone());
                    p
                }
                // A file that can't be read restricts no less than before: the last reading that worked, else
                // every site asks first.
                Err(e) => {
                    if !cache.warned {
                        cache.warned = true;
                        let fallback = cache.good.is_some();
                        dispatch2::DispatchQueue::main()
                            .exec_async(move || crate::app::site_policy_notice(fallback));
                    }
                    crate::log::log(format!(
                        "agent site policies: {FILE} can't be read ({e}); {}",
                        if cache.good.is_some() {
                            "the last reading stays in force"
                        } else {
                            "every site asks first until it can be"
                        }
                    ));
                    cache.good.clone().unwrap_or(SitePolicies {
                        unreadable: true,
                        ..Default::default()
                    })
                }
            };
            cache.read = Some((mtime, read));
        }
    }
    cache
        .read
        .as_ref()
        .map(|(_, p)| p.clone())
        .unwrap_or_default()
}

/// Whether any site has a policy (the user's file or the host's flags): with none, nothing needs checking.
pub fn any() -> bool {
    let file = file();
    // A file that can't be read restricts every site (`ask`): there is something to check then too.
    !flags().sites.is_empty() || file.unreadable || !file.sites.is_empty()
}

/// The answer for an address and the site it was set for: the host's flag when one covers it, else the user's file.
/// `None`: no site of theirs covers it (`allow`).
pub fn for_url(url: &str) -> Option<(String, Entry, bool)> {
    if let Some((site, e)) = flags().for_url(url) {
        return Some((site, e, true));
    }
    file().for_url(url).map(|(site, e)| (site, e, false))
}

/// The policy for an address (`allow` when none covers it).
pub fn policy_for(url: &str) -> Policy {
    for_url(url).map_or(Policy::Allow, |(_, e, _)| e.policy)
}

/// Whether agents' sends on the site of an address go without the user's yes (D-50: "Always for this site"). A
/// permission, so it holds for the site it was given for only, not its subdomains (a policy that restricts does).
pub fn sends_go(url: &str) -> bool {
    let Some(host) = pw_core::site_notes::site_of(url) else {
        return false;
    };
    for_url(url).is_some_and(|(site, e, _)| e.sends && site == host)
}

/// Lets agents' sends on `site` go without the user's yes, or asks again (D-50), from the bar or the site panel.
pub fn set_sends(site: &str, sends: bool) -> Result<(), String> {
    rewrite(|all| all.set_sends(site, sends))
}

/// Sets a site's policy (`None`: back to `allow`), from the browser's site panel: the file is rewritten under its
/// lock, read again first (`pw site-policy` may write it too).
pub fn set(site: &str, policy: Option<Policy>) -> Result<(), String> {
    rewrite(|all| all.set(site, policy))
}

fn rewrite(change: impl FnOnce(&mut SitePolicies) -> Result<(), String>) -> Result<(), String> {
    let profile = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|c| c.profile.clone())
        .ok_or("no profile")?;
    let mut change = Some(change);
    let good = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|c| c.good.clone());
    let path = profile.join(FILE);
    let done = pw_core::sealed::rewrite(&path, |now| {
        // A file that can't be read is kept aside (as `….unreadable`), and the change goes on the last reading that
        // worked.
        let mut all = match now.map(SitePolicies::read_json) {
            None => SitePolicies::default(),
            Some(Ok(p)) => p,
            Some(Err(_)) => {
                let _ = std::fs::copy(&path, path.with_extension("json.unreadable")); // io-ok: a user's change, rare
                good.clone().unwrap_or_default()
            }
        };
        if let Some(change) = change.take() {
            change(&mut all)?;
        }
        Ok(Some(all.to_json()))
    });
    // The user's own change counts from the next check, not a second later.
    if let Some(cache) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        cache.looked = None;
    }
    done
}

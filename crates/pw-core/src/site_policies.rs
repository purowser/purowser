//! What agents may do on each site (D-49): the user's answer per site, kept in the profile's
//! `agent-site-policies.json`. Written by the browser's site panel and `pw site-policy`, overridden for a daemon's
//! sessions by `purowserd --site-policy`. No protocol method writes it, so agents never change it.
//!
//! A site is a host without a leading `www.` (an IP address or `localhost` as written); its answer covers its
//! subdomains, and the most specific site set wins (`mail.example.com` over `example.com`). A host the user didn't
//! name is `allow`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "agent-site-policies.json";
const VERSION: u32 = 1;
/// The host's (and the daemon's) flag: `--site-policy <site>=<policy>`, repeatable.
pub const FLAG: &str = "--site-policy";

/// What agents may do on a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Policy {
    /// As without a policy.
    Allow,
    /// Open and read freely; every action that changes something waits for the user's yes.
    Ask,
    /// Open and read; nothing that changes the page or sends.
    ReadOnly,
    /// Not opened at all: a tab that would arrive there is stopped before its request.
    Block,
}

impl Policy {
    pub const ALL: [Policy; 4] = [Policy::Allow, Policy::Ask, Policy::ReadOnly, Policy::Block];

    pub fn name(self) -> &'static str {
        match self {
            Policy::Allow => "allow",
            Policy::Ask => "ask",
            Policy::ReadOnly => "read-only",
            Policy::Block => "block",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == s)
    }

    /// The stricter of two (a frame of another site, a request to another site: both count).
    pub fn stricter(self, other: Policy) -> Policy {
        let rank = |p: Policy| Self::ALL.iter().position(|q| *q == p).unwrap_or(0);
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

/// One site's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub policy: Policy,
    /// D-50: an agent's send on this site goes without the user's yes ("Always for this site").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sends: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitePolicies {
    pub sites: BTreeMap<String, Entry>,
    /// The user's file is there and can't be read (cut short, damaged), and no reading of it is known: every site
    /// is `ask` until it can be, rather than none restricted.
    pub unreadable: bool,
}

#[derive(Serialize, Deserialize)]
struct OnDisk {
    version: u32,
    #[serde(default)]
    sites: BTreeMap<String, serde_json::Value>,
}

impl SitePolicies {
    /// Reads the file; a site whose entry or name this build doesn't know (a newer file, a hand edit) is left out.
    /// A file that isn't of this form at all reads as none.
    pub fn from_json(bytes: &[u8]) -> Self {
        Self::read_json(bytes).unwrap_or_default()
    }

    /// `from_json`, but a file that isn't of this form at all (cut short, damaged) is an error, apart from a file
    /// with no sites.
    pub fn read_json(bytes: &[u8]) -> Result<Self, String> {
        let disk = serde_json::from_slice::<OnDisk>(bytes).map_err(|e| e.to_string())?;
        let sites = disk
            .sites
            .into_iter()
            .filter_map(|(site, v)| {
                let site = site_key(&site).ok()?;
                let entry = serde_json::from_value::<Entry>(v).ok()?;
                Some((site, entry))
            })
            .collect();
        Ok(Self {
            sites,
            unreadable: false,
        })
    }

    pub fn to_json(&self) -> Vec<u8> {
        let disk = OnDisk {
            version: VERSION,
            sites: self
                .sites
                .iter()
                .filter_map(|(k, e)| Some((k.clone(), serde_json::to_value(e).ok()?)))
                .collect(),
        };
        serde_json::to_vec_pretty(&disk).unwrap_or_default()
    }

    /// Sets a site's policy (`None`: back to the default, `allow`). Its sends answer goes with it when the site is
    /// set back.
    pub fn set(&mut self, site: &str, policy: Option<Policy>) -> Result<(), String> {
        let site = site_key(site)?;
        match policy {
            None => {
                self.sites.remove(&site);
            }
            Some(policy) => {
                let sends = self.sites.get(&site).is_some_and(|e| e.sends);
                self.sites.insert(site, Entry { policy, sends });
            }
        }
        Ok(())
    }

    /// Lets an agent's sends on `site` go without the user's yes (D-50), or asks again.
    pub fn set_sends(&mut self, site: &str, sends: bool) -> Result<(), String> {
        let site = site_key(site)?;
        let entry = self.sites.entry(site.clone()).or_insert(Entry {
            policy: Policy::Allow,
            sends: false,
        });
        entry.sends = sends;
        // Nothing left to say about the site: it is `allow` and asks before sends, as every site not listed.
        if !sends && entry.policy == Policy::Allow {
            self.sites.remove(&site);
        }
        Ok(())
    }

    /// The answer for a host: the most specific site set that is the host or one of its parents, and that site.
    pub fn for_host(&self, host: &str) -> Option<(&str, Entry)> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        self.sites
            .iter()
            .filter(|(site, _)| host == site.as_str() || host.ends_with(&format!(".{site}")))
            .max_by_key(|(site, _)| site.len())
            .map(|(site, e)| (site.as_str(), *e))
    }

    /// The answer for an address: its host's (`allow` with no site, for an address that isn't on the web).
    pub fn for_url(&self, url: &str) -> Option<(String, Entry)> {
        let host = crate::site_notes::site_of(url)?;
        if self.unreadable {
            let site = site_key(&host).unwrap_or(host);
            return Some((
                site,
                Entry {
                    policy: Policy::Ask,
                    sends: false,
                },
            ));
        }
        self.for_host(&host).map(|(s, e)| (s.to_string(), e))
    }

    /// The policy for an address (`allow` when no site of the user's covers it).
    pub fn policy_for(&self, url: &str) -> Policy {
        self.for_url(url).map_or(Policy::Allow, |(_, e)| e.policy)
    }
}

/// A site as the user names it (`example.com`, `https://www.example.com/x`, `localhost:8080`): its host without a
/// leading `www.`, lowercased, with no port. Only the ASCII form of a name is taken (`xn--…`), as the browser sees
/// it: a name with other letters would never match.
pub fn site_key(input: &str) -> Result<String, String> {
    let s = input.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let host = s.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    // An IPv6 address keeps its brackets (`[::1]`), as the browser's addresses write it.
    let host = if let Some(end) = host.find(']').filter(|_| host.starts_with('[')) {
        &host[..=end]
    } else {
        host.rsplit_once(':')
            .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
            .map_or(host, |(h, _)| h)
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.is_empty() {
        return Err(format!("no site in {input:?}"));
    }
    if !host.is_ascii() {
        return Err(format!(
            "{input:?}: give the site's ASCII form (xn--…), as the address bar shows it when you copy the address"
        ));
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
    {
        return Err(format!("{input:?} isn't a site"));
    }
    Ok(host)
}

/// `--site-policy <site>=<policy>`.
pub fn parse_flag(s: &str) -> Result<(String, Policy), String> {
    let (site, policy) = s
        .rsplit_once('=')
        .ok_or_else(|| format!("{FLAG} takes <site>=<allow|ask|read-only|block>, not {s:?}"))?;
    let site = site_key(site)?;
    let policy = Policy::from_name(policy.trim()).ok_or_else(|| {
        format!("{FLAG} {site}= takes allow, ask, read-only or block, not {policy:?}")
    })?;
    Ok((site, policy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(sites: &[(&str, Policy)]) -> SitePolicies {
        let mut p = SitePolicies::default();
        for (s, policy) in sites {
            p.set(s, Some(*policy)).unwrap();
        }
        p
    }

    #[test]
    fn a_site_covers_its_subdomains_and_the_most_specific_wins() {
        let p = with(&[
            ("example.com", Policy::ReadOnly),
            ("mail.example.com", Policy::Block),
        ]);
        assert_eq!(p.policy_for("https://example.com/a"), Policy::ReadOnly);
        assert_eq!(p.policy_for("https://www.example.com/"), Policy::ReadOnly);
        assert_eq!(p.policy_for("https://docs.example.com/"), Policy::ReadOnly);
        assert_eq!(
            p.policy_for("https://mail.example.com/inbox"),
            Policy::Block
        );
        assert_eq!(p.policy_for("https://x.mail.example.com/"), Policy::Block);
        // Look-alikes aren't the site.
        assert_eq!(p.policy_for("https://notexample.com/"), Policy::Allow);
        assert_eq!(
            p.policy_for("https://example.com.evil.test/"),
            Policy::Allow
        );
        assert_eq!(p.policy_for("about:blank"), Policy::Allow);
    }

    #[test]
    fn local_hosts_match_with_any_port() {
        let p = with(&[
            ("127.0.0.1", Policy::Block),
            ("localhost:3000", Policy::Ask),
        ]);
        assert_eq!(p.policy_for("http://127.0.0.1:8080/x"), Policy::Block);
        assert_eq!(p.policy_for("http://localhost:9999/"), Policy::Ask);
        assert_eq!(p.policy_for("http://127.0.0.2/"), Policy::Allow);
    }

    #[test]
    fn sites_are_named_one_way() {
        assert_eq!(
            site_key("https://WWW.Example.com:443/x?y").unwrap(),
            "example.com"
        );
        assert_eq!(site_key("user@example.com").unwrap(), "example.com");
        assert_eq!(
            site_key("xn--bcher-kva.example").unwrap(),
            "xn--bcher-kva.example"
        );
        assert_eq!(site_key("http://[::1]:8080/").unwrap(), "[::1]");
        assert!(site_key("bücher.example").is_err(), "only the ASCII form");
        assert!(site_key("").is_err());
        assert!(site_key("a b").is_err());
    }

    #[test]
    fn the_file_round_trips_and_skips_what_it_doesnt_know() {
        let mut p = with(&[("example.com", Policy::Ask), ("bank.test", Policy::Block)]);
        p.set_sends("shop.test", true).unwrap();
        let back = SitePolicies::from_json(&p.to_json());
        assert_eq!(back, p);
        assert_eq!(
            back.for_host("shop.test").map(|(_, e)| e),
            Some(Entry {
                policy: Policy::Allow,
                sends: true
            })
        );
        let odd = br#"{"version": 1, "sites": {"a.test": {"policy": "sometimes"}, "b.test": {"policy": "block"}}}"#;
        let read = SitePolicies::from_json(odd);
        assert_eq!(read.policy_for("https://a.test/"), Policy::Allow);
        assert_eq!(read.policy_for("https://b.test/"), Policy::Block);
        p.set("example.com", None).unwrap();
        assert_eq!(p.policy_for("https://example.com/"), Policy::Allow);
    }

    #[test]
    fn the_stricter_of_two() {
        assert_eq!(Policy::Allow.stricter(Policy::Ask), Policy::Ask);
        assert_eq!(Policy::Block.stricter(Policy::ReadOnly), Policy::Block);
        assert_eq!(Policy::ReadOnly.stricter(Policy::Ask), Policy::ReadOnly);
        assert_eq!(
            parse_flag("bank.test=block").unwrap(),
            ("bank.test".into(), Policy::Block)
        );
        assert!(parse_flag("bank.test=never").is_err());
    }

    /// A file that can't be read isn't one with no sites: the browser keeps apart "none" from "unknown".
    #[test]
    fn a_damaged_file_is_not_an_empty_one() {
        assert!(SitePolicies::read_json(br#"{"version": 1, "sites": {"#).is_err());
        assert_eq!(
            SitePolicies::read_json(br#"{"version": 1, "sites": {}}"#),
            Ok(SitePolicies::default())
        );
        let unknown = SitePolicies {
            unreadable: true,
            ..Default::default()
        };
        assert_eq!(unknown.policy_for("https://shop.test/cart"), Policy::Ask);
        assert_eq!(
            unknown.for_url("https://www.shop.test/").map(|(s, _)| s),
            Some("shop.test".to_string())
        );
    }
}

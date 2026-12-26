//! What the proxy saw: exchanges in a bounded in-memory ring, interception rules, and held requests.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use bytes::Bytes;
use pw_protocol::net::{
    Body, Decision, Exchange, ExchangeState, ExchangeSummary, Header, Rule, RuleAction, RuleInfo,
    WsStats,
};
use pw_protocol::types::{ActionId, PageId};
use tokio::sync::oneshot;

use crate::secrets::{Masker, Vault};

/// A shown body decodes to at most this much (a decompression bomb stops here).
const DECODED_LIMIT: usize = 8 << 20;

/// Who a request belongs to, as the host could tell.
#[derive(Debug, Clone, Default)]
pub struct Attribution {
    pub page: Option<PageId>,
    /// The agent that owns `page` (`None`: a human tab, or unknown).
    pub owner: Option<String>,
    pub action: Option<ActionId>,
}

pub(crate) struct Record {
    pub id: u64,
    pub ts: u64,
    pub started: Instant,
    pub method: String,
    pub url: String,
    pub resource: Option<String>,
    pub decrypted: bool,
    pub attribution: Attribution,
    pub request_headers: Vec<Header>,
    /// Kept (up to the replay limit) whether or not body capture is on: `net.replay` needs it.
    pub request_body: Bytes,
    pub request_size: u64,
    pub request_truncated: bool,
    pub state: ExchangeState,
    pub status: Option<u16>,
    pub response_headers: Vec<Header>,
    pub response_body: Option<Bytes>,
    pub response_size: u64,
    pub response_truncated: bool,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
    pub rule: Option<String>,
    pub ws: Option<WsStats>,
    pub replay_of: Option<u64>,
}

pub(crate) struct StoredRule {
    pub info: RuleInfo,
    pub owner: Option<String>,
    /// Applies to every request of the session, not only the owner's pages (headless sessions).
    pub all: bool,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    records: VecDeque<Record>,
    by_id: HashMap<u64, usize>,
    /// Index shift: `by_id` positions are relative to the ring's start when they were inserted.
    popped: usize,
    rules: Vec<StoredRule>,
    next_rule: u64,
    held: HashMap<u64, oneshot::Sender<Decision>>,
    body_bytes: usize,
    /// Secrets seen in the traffic, for agents' placeholders (D-39).
    vault: Vault,
}

pub(crate) struct Store {
    inner: Mutex<Inner>,
    keep: usize,
    body_budget: usize,
    /// Bumped by every change, so viewers redraw only when something happened.
    revision: std::sync::atomic::AtomicU64,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Whether an address has these words, or, with a `*` among them, a part they match as a pattern does.
pub(crate) fn has(words: &str, url: &str) -> bool {
    match words.contains('*') {
        true => glob(&format!("*{words}*"), url),
        false => url.contains(words),
    }
}

/// `*` matches any run of characters, `?` one; case-sensitive (URLs).
pub(crate) fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn body(bytes: &[u8], size: u64, truncated: bool) -> Body {
    match std::str::from_utf8(bytes) {
        Ok(text) => Body {
            size,
            text: Some(text.to_string()),
            base64: None,
            truncated,
        },
        // A body cut inside a multi-byte character is still text.
        Err(e) if truncated && e.error_len().is_none() => Body {
            size,
            text: Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()),
            base64: None,
            truncated,
        },
        Err(_) => Body {
            size,
            text: None,
            base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
            truncated,
        },
    }
}

/// What a viewer gets to see of an exchange.
#[derive(Debug, Clone, Copy)]
pub enum View {
    /// Everything, as captured (the user's network panel).
    Full,
    /// Secrets as placeholders (D-39): cookies, credential headers and query values, known values anywhere.
    Agent,
}

impl Record {
    fn summary(&self, mask: Option<&Masker<'_>>) -> ExchangeSummary {
        ExchangeSummary {
            id: self.id,
            ts: self.ts,
            method: self.method.clone(),
            url: mask.map_or_else(|| self.url.clone(), |m| m.url(&self.url)),
            state: self.state,
            status: self.status,
            duration_ms: self.duration_ms,
            size: (self.state != ExchangeState::Pending || self.response_size > 0)
                .then_some(self.response_size),
            page: self.attribution.page.clone(),
            action: self.attribution.action.clone(),
            resource: self.resource.clone(),
            decrypted: self.decrypted,
            rule: self.rule.clone(),
        }
    }

    fn exchange(&self, bodies: bool, mask: Option<&Masker<'_>>) -> Exchange {
        let redact_headers = |h: &[Header]| -> Vec<Header> {
            h.iter()
                .map(|h| match mask {
                    Some(m) => m.header(&self.url, h),
                    None => h.clone(),
                })
                .collect()
        };
        let redact_body = |mut b: Body| -> Body {
            if let (Some(m), Some(t)) = (mask, b.text.as_mut()) {
                *t = m.text(t);
            }
            b
        };
        // Bodies are shown decoded from their Content-Encoding, so masking sees the real text.
        let body = |bytes: &[u8], headers: &[Header], size: u64, truncated: bool| -> Body {
            let encoding = headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("content-encoding"))
                .map(|h| h.value.as_str());
            match encoding.and_then(|e| crate::encoding::decode(e, bytes, DECODED_LIMIT)) {
                Some(d) => {
                    let cut = truncated || d.len() >= DECODED_LIMIT;
                    body(&d, size, cut)
                }
                None => body(bytes, size, truncated),
            }
        };
        Exchange {
            summary: self.summary(mask),
            request_headers: redact_headers(&self.request_headers),
            request_body: (bodies && self.request_size > 0).then(|| {
                redact_body(body(
                    &self.request_body,
                    &self.request_headers,
                    self.request_size,
                    self.request_truncated,
                ))
            }),
            response_headers: redact_headers(&self.response_headers),
            response_body: if bodies {
                self.response_body.as_ref().map(|b| {
                    redact_body(body(
                        b,
                        &self.response_headers,
                        self.response_size,
                        self.response_truncated,
                    ))
                })
            } else {
                None
            },
            error: self.error.clone(),
            ws: self.ws.clone(),
            replay_of: self.replay_of,
        }
    }
}

impl Store {
    pub fn new(keep: usize, body_budget: usize) -> Self {
        Self {
            inner: Default::default(),
            revision: Default::default(),
            keep,
            body_budget,
        }
    }

    fn with<T>(&self, id: u64, f: impl FnOnce(&mut Record) -> T) -> Option<T> {
        let mut inner = self.inner.lock().unwrap();
        let popped = inner.popped;
        let pos = (*inner.by_id.get(&id)?).checked_sub(popped)?;
        inner.records.get_mut(pos).map(f)
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn bump(&self) {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn insert(&self, make: impl FnOnce(u64) -> Record) -> u64 {
        self.bump();
        let mut inner = self.inner.lock().unwrap();
        inner.next_id += 1;
        let id = inner.next_id;
        let r = make(id);
        inner.vault.learn(
            &r.url,
            &r.request_headers,
            &r.response_headers,
            &r.attribution,
        );
        let pos = inner.popped + inner.records.len();
        inner.by_id.insert(id, pos);
        inner.records.push_back(r);
        while inner.records.len() > self.keep {
            if let Some(old) = inner.records.pop_front() {
                inner.by_id.remove(&old.id);
                inner.held.remove(&old.id);
                inner.body_bytes -=
                    old.response_body.as_ref().map_or(0, |b| b.len()) + old.request_body.len();
                inner.popped += 1;
            }
        }
        id
    }

    pub fn update<T>(&self, id: u64, f: impl FnOnce(&mut Record) -> T) -> Option<T> {
        self.bump();
        let mut inner = self.inner.lock().unwrap();
        let popped = inner.popped;
        let pos = (*inner.by_id.get(&id)?).checked_sub(popped)?;
        let Inner { records, vault, .. } = &mut *inner;
        let r = records.get_mut(pos)?;
        let out = f(r);
        // Headers arrive (response) or change (interception) after the record was made.
        vault.learn(
            &r.url,
            &r.request_headers,
            &r.response_headers,
            &r.attribution,
        );
        Some(out)
    }

    /// Runs `f` on the record with what `view` masks it with.
    fn viewed<T>(
        &self,
        id: u64,
        view: View,
        secrets: &[String],
        f: impl FnOnce(&Record, Option<&Masker<'_>>) -> T,
    ) -> Option<T> {
        let inner = self.inner.lock().unwrap();
        let pos = (*inner.by_id.get(&id)?).checked_sub(inner.popped)?;
        let r = inner.records.get(pos)?;
        match view {
            View::Full => Some(f(r, None)),
            View::Agent => Some(f(r, Some(&inner.vault.masker(secrets)))),
        }
    }

    /// `text` as an agent would see it: known secret values and token-shaped values as placeholders.
    pub fn mask_text(&self, text: &str, secrets: &[String]) -> String {
        let inner = self.inner.lock().unwrap();
        inner.vault.masker(secrets).text(text)
    }

    /// Every string of `v` as `mask_text` masks text (an answer, an event, a journal entry).
    pub fn mask_json(&self, v: &mut serde_json::Value, secrets: &[String]) {
        let inner = self.inner.lock().unwrap();
        inner.vault.masker(secrets).json(v);
    }

    /// `url` as an agent would see it: credential query values as their slot's placeholder, the rest as `mask_text`.
    pub fn mask_url(&self, url: &str, secrets: &[String]) -> String {
        let inner = self.inner.lock().unwrap();
        inner.vault.masker(secrets).url(url)
    }

    /// Whether masking would change `text` (it holds a known secret).
    pub fn masks(&self, text: &str, secrets: &[String]) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.vault.masker(secrets).text(text) != text
    }

    /// `m` with its placeholders resolved for a request to `target` (D-39), or why it can't be.
    pub fn resolve_placeholders(
        &self,
        m: &pw_protocol::net::Modification,
        target: &str,
        visible: impl Fn(&Attribution) -> bool,
    ) -> Result<pw_protocol::net::Modification, String> {
        self.inner.lock().unwrap().vault.resolve(m, target, visible)
    }

    /// Stores a body's kept part, evicting the oldest bodies past the memory budget.
    pub fn set_body(&self, id: u64, request: bool, bytes: Bytes, size: u64, truncated: bool) {
        self.bump();
        let mut inner = self.inner.lock().unwrap();
        let popped = inner.popped;
        let Some(pos) = inner.by_id.get(&id).and_then(|p| p.checked_sub(popped)) else {
            return;
        };
        let len = bytes.len();
        let Some(r) = inner.records.get_mut(pos) else {
            return;
        };
        let old = if request {
            r.request_size = size;
            r.request_truncated = truncated;
            std::mem::replace(&mut r.request_body, bytes).len()
        } else {
            r.response_size = size;
            r.response_truncated = truncated;
            r.response_body.replace(bytes).map_or(0, |b| b.len())
        };
        inner.body_bytes = inner.body_bytes + len - old;
        let mut i = 0;
        while inner.body_bytes > self.body_budget && i < inner.records.len() {
            let r = &mut inner.records[i];
            let freed = r.response_body.take().map_or(0, |b| b.len())
                + std::mem::take(&mut r.request_body).len();
            inner.body_bytes -= freed;
            i += 1;
        }
    }

    pub fn summary(&self, id: u64, view: View, secrets: &[String]) -> Option<ExchangeSummary> {
        self.viewed(id, view, secrets, |r, m| r.summary(m))
    }

    pub fn get(&self, id: u64, bodies: bool, view: View, secrets: &[String]) -> Option<Exchange> {
        self.viewed(id, view, secrets, |r, m| r.exchange(bodies, m))
    }

    pub fn attribution(&self, id: u64) -> Option<Attribution> {
        self.with(id, |r| r.attribution.clone())
    }

    /// Summaries with `id > since` that `visible` lets through, oldest first.
    pub fn list(
        &self,
        since: u64,
        limit: usize,
        view: View,
        secrets: &[String],
        visible: impl Fn(&Attribution) -> bool,
        filter: impl Fn(&Record) -> bool,
    ) -> Vec<ExchangeSummary> {
        let inner = self.inner.lock().unwrap();
        let mask = matches!(view, View::Agent).then(|| inner.vault.masker(secrets));
        inner
            .records
            .iter()
            .filter(|r| r.id > since && visible(&r.attribution) && filter(r))
            .take(limit)
            .map(|r| r.summary(mask.as_ref()))
            .collect()
    }

    /// The newest captured request header named `name` (the pages' `User-Agent`, …).
    pub fn latest_header(&self, name: &str) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner.records.iter().rev().find_map(|r| {
            r.request_headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case(name))
                .map(|h| h.value.clone())
        })
    }

    /// The request as captured, for replay: method, url, headers, body.
    pub fn request(&self, id: u64) -> Option<(String, String, Vec<Header>, Bytes, bool)> {
        self.with(id, |r| {
            (
                r.method.clone(),
                r.url.clone(),
                r.request_headers.clone(),
                r.request_body.clone(),
                r.request_truncated,
            )
        })
    }

    // ── Rules ───────────────────────────────────────────────────────────────────────────────────────────────

    pub fn add_rule(&self, rule: Rule, owner: Option<String>, all: bool) -> RuleInfo {
        let mut inner = self.inner.lock().unwrap();
        inner.next_rule += 1;
        let info = RuleInfo {
            id: inner.next_rule,
            rule,
        };
        inner.rules.push(StoredRule {
            info: info.clone(),
            owner,
            all,
        });
        info
    }

    pub fn rules(&self, owner: Option<&str>) -> Vec<RuleInfo> {
        let inner = self.inner.lock().unwrap();
        inner
            .rules
            .iter()
            .filter(|r| r.owner.as_deref() == owner)
            .map(|r| r.info.clone())
            .collect()
    }

    pub fn remove_rule(&self, id: u64, owner: Option<&str>) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let before = inner.rules.len();
        inner
            .rules
            .retain(|r| !(r.info.id == id && r.owner.as_deref() == owner));
        inner.rules.len() != before
    }

    /// Removes an agent's rules (it disconnected for good, or was forgotten).
    pub fn remove_rules_of(&self, owner: &str) {
        let mut inner = self.inner.lock().unwrap();
        inner.rules.retain(|r| r.owner.as_deref() != Some(owner));
    }

    /// The first rule matching this request that its owner may apply here.
    pub fn matching(
        &self,
        method: &str,
        url: &str,
        who: &Attribution,
    ) -> Option<(u64, Option<String>, RuleAction)> {
        let inner = self.inner.lock().unwrap();
        inner
            .rules
            .iter()
            .find(|r| {
                (r.all || (r.owner.is_some() && r.owner == who.owner))
                    && r.info
                        .rule
                        .method
                        .as_deref()
                        .is_none_or(|m| m.eq_ignore_ascii_case(method))
                    && r.info.rule.url.as_deref().is_none_or(|p| glob(p, url))
            })
            .map(|r| (r.info.id, r.owner.clone(), r.info.rule.action.clone()))
    }

    // ── Held requests ───────────────────────────────────────────────────────────────────────────────────────

    pub fn hold(&self, id: u64) -> oneshot::Receiver<Decision> {
        let (tx, rx) = oneshot::channel();
        self.inner.lock().unwrap().held.insert(id, tx);
        rx
    }

    pub fn release(&self, id: u64, decision: Decision) -> bool {
        let tx = self.inner.lock().unwrap().held.remove(&id);
        tx.is_some_and(|tx| tx.send(decision).is_ok())
    }

    pub fn forget_hold(&self, id: u64) {
        self.inner.lock().unwrap().held.remove(&id);
    }

    /// Lets every held request go on unchanged.
    pub fn release_all(&self) {
        let held: Vec<_> = self.inner.lock().unwrap().held.drain().collect();
        for (_, tx) in held {
            let _ = tx.send(Decision::Continue(Default::default()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u64, url: &str, owner: Option<&str>) -> Record {
        Record {
            id,
            ts: 0,
            started: Instant::now(),
            method: "GET".into(),
            url: url.into(),
            resource: None,
            decrypted: true,
            attribution: Attribution {
                owner: owner.map(str::to_string),
                ..Default::default()
            },
            request_headers: vec![
                Header::new("Cookie", "sid=1"),
                Header::new("X-Note", "pw-secret-1"),
            ],
            request_body: Bytes::new(),
            request_size: 0,
            request_truncated: false,
            state: ExchangeState::Pending,
            status: None,
            response_headers: vec![],
            response_body: None,
            response_size: 0,
            response_truncated: false,
            duration_ms: None,
            error: None,
            rule: None,
            ws: None,
            replay_of: None,
        }
    }

    #[test]
    fn compressed_bodies_are_shown_decoded_and_masked() {
        use std::io::Write;
        let s = Store::new(10, 1 << 20);
        let id = s.insert(|id| {
            let mut r = record(id, "https://a.test/api", None);
            r.response_headers = vec![Header::new("Content-Encoding", "gzip")];
            r
        });
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(br#"{"you":"PW_CANARY_typed_99"}"#).unwrap();
        let gz = Bytes::from(e.finish().unwrap());
        let n = gz.len() as u64;
        s.set_body(id, false, gz, n, false);
        let secrets = vec!["PW_CANARY_typed_99".to_string()];
        let a = s.get(id, true, View::Agent, &secrets).unwrap();
        let body = a.response_body.unwrap();
        assert_eq!(body.text.as_deref(), Some(r#"{"you":"⟦pw:secret⟧"}"#));
        assert!(body.base64.is_none(), "never the compressed bytes");
        let full = s.get(id, true, View::Full, &secrets).unwrap();
        assert_eq!(
            full.response_body.unwrap().text.as_deref(),
            Some(r#"{"you":"PW_CANARY_typed_99"}"#)
        );
    }

    #[test]
    fn globs() {
        assert!(glob("https://a.test/*", "https://a.test/x/y?z"));
        assert!(glob("*/api/?", "https://b.test/api/1"));
        assert!(!glob("*/api/?", "https://b.test/api/12"));
        assert!(glob("*", ""));
        assert!(!glob("https://a.test/", "https://a.test/x"));
        assert!(has("api/offers?", "https://a.test/api/offers?x=1"));
        assert!(!has("api/offers?", "https://a.test/api/offers/1"));
        assert!(has("*api/offers*", "https://a.test/api/offers?x=1"));
        assert!(has("api/*/1", "https://a.test/api/offers/1?x"));
        assert!(!has("*api/tides*", "https://a.test/api/offers"));
    }

    #[test]
    fn ring_keeps_the_newest_and_ids_stay_valid() {
        let s = Store::new(3, 1 << 20);
        for i in 0..5 {
            s.insert(|id| record(id, &format!("https://a.test/{i}"), None));
        }
        let all = s.list(0, 100, View::Full, &[], |_| true, |_| true);
        assert_eq!(all.iter().map(|e| e.id).collect::<Vec<_>>(), vec![3, 4, 5]);
        assert!(s.summary(1, View::Full, &[]).is_none());
        assert_eq!(
            s.summary(4, View::Full, &[]).unwrap().url,
            "https://a.test/3"
        );
    }

    #[test]
    fn agents_see_placeholders_for_cookies_and_typed_secrets() {
        let s = Store::new(10, 1 << 20);
        let id = s.insert(|id| record(id, "https://a.test/", None));
        s.set_body(
            id,
            false,
            Bytes::from_static(b"token pw-secret-1 end"),
            21,
            false,
        );
        let secrets = vec!["pw-secret-1".to_string()];
        let a = s.get(id, true, View::Agent, &secrets).unwrap();
        assert_eq!(a.request_headers[0].value, "sid=⟦pw:cookie:a.test:sid⟧");
        assert_eq!(a.request_headers[1].value, "⟦pw:secret⟧");
        assert_eq!(
            a.response_body.unwrap().text.unwrap(),
            "token ⟦pw:secret⟧ end"
        );
        let full = s.get(id, true, View::Full, &secrets).unwrap();
        assert_eq!(full.request_headers[0].value, "sid=1");
    }

    #[test]
    fn rules_apply_to_their_owners_pages_unless_session_wide() {
        let s = Store::new(10, 1 << 20);
        s.add_rule(
            Rule {
                url: Some("*/api/*".into()),
                method: None,
                action: RuleAction::Drop,
            },
            Some("a1".into()),
            false,
        );
        let mine = Attribution {
            owner: Some("a1".into()),
            ..Default::default()
        };
        let human = Attribution::default();
        assert!(s.matching("GET", "https://x.test/api/1", &mine).is_some());
        assert!(s.matching("GET", "https://x.test/api/1", &human).is_none());
        assert!(s.matching("GET", "https://x.test/other", &mine).is_none());
        s.add_rule(
            Rule {
                url: None,
                method: Some("post".into()),
                action: RuleAction::Hold,
            },
            Some("a2".into()),
            true,
        );
        assert!(s.matching("POST", "https://x.test/", &human).is_some());
        assert!(s.remove_rule(2, Some("a2")));
        assert!(!s.remove_rule(1, Some("a2")), "not someone else's rule");
    }

    #[test]
    fn body_budget_evicts_oldest_bodies() {
        let s = Store::new(10, 10);
        let a = s.insert(|id| record(id, "https://a.test/1", None));
        let b = s.insert(|id| record(id, "https://a.test/2", None));
        s.set_body(a, false, Bytes::from_static(b"12345678"), 8, false);
        s.set_body(b, false, Bytes::from_static(b"12345678"), 8, false);
        assert!(
            s.get(a, true, View::Full, &[])
                .unwrap()
                .response_body
                .is_none()
        );
        assert!(
            s.get(b, true, View::Full, &[])
                .unwrap()
                .response_body
                .is_some()
        );
    }
}

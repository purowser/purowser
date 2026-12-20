//! Secrets in captured traffic (D-39). Agents never see a credential's value: each one shows as a placeholder that
//! names its slot (`⟦pw:cookie:a.test:sid⟧`, `⟦pw:header:https://a.test:authorization⟧`,
//! `⟦pw:query:https://a.test:access_token⟧`). The proxy puts the live value back only in that same slot of a request
//! it sends for the session to the same host (cookies) or origin (headers, query parameters). Values the user typed
//! through `act.fill_secret` show as `⟦pw:secret⟧`, and JWT-shaped values nobody named as `⟦pw:jwt⟧`; neither can be
//! resolved.

use std::borrow::Cow;
use std::collections::HashMap;

use pw_protocol::net::{Header, Modification};

use crate::store::Attribution;

const OPEN: &str = "⟦pw:";
/// `⟦` percent-encoded, as it appears in a URL an agent encoded.
const OPEN_ENCODED: &str = "%E2%9F%A6";
const CLOSE: char = '⟧';
/// Shorter values are masked in their own slot only: anywhere else they would hide ordinary text.
const MIN_ANYWHERE: usize = 8;
/// Values remembered for masking, old ones included (a rotated token is still a secret).
const MAX_VALUES: usize = 10_000;
/// Distinct (page, owner) pairs remembered per slot, for who may resolve it.
const MAX_SEEN: usize = 16;

/// Query parameter names whose values are credentials.
const QUERY_NAMES: &[&str] = &[
    "access_token",
    "refresh_token",
    "id_token",
    "token",
    "auth",
    "auth_token",
    "api_key",
    "apikey",
    "key",
    "code",
    "sig",
    "signature",
    "session",
    "sessionid",
    "sid",
    "password",
    "secret",
    "client_secret",
    "oauth_token",
    "oauth_verifier",
    "ticket",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Cookie,
    Header,
    Query,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Cookie => "cookie",
            Kind::Header => "header",
            Kind::Query => "query",
        }
    }
}

/// Where a secret lives: a cookie of a host, a header or query parameter of an origin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Slot {
    kind: Kind,
    scope: String,
    name: String,
}

impl Slot {
    fn placeholder(&self) -> String {
        format!(
            "{OPEN}{}:{}:{}{CLOSE}",
            self.kind.as_str(),
            self.scope,
            self.name
        )
    }

    /// The slot a whole placeholder names (`⟦pw:kind:scope:name⟧`; the scope may contain `:`, the name can't).
    fn parse(placeholder: &str) -> Option<Slot> {
        let inner = placeholder.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
        let (kind, rest) = inner.split_once(':')?;
        let (scope, name) = rest.rsplit_once(':')?;
        let kind = match kind {
            "cookie" => Kind::Cookie,
            "header" => Kind::Header,
            "query" => Kind::Query,
            _ => return None,
        };
        (!scope.is_empty() && !name.is_empty()).then(|| Slot {
            kind,
            scope: scope.into(),
            name: name.into(),
        })
    }
}

struct Entry {
    value: String,
    seen: Vec<Attribution>,
}

/// The secrets seen in the session's traffic, by slot (latest value) and by value (every value ever seen).
#[derive(Default)]
pub(crate) struct Vault {
    slots: HashMap<Slot, Entry>,
    by_value: HashMap<String, Slot>,
}

/// `(origin, host)` of a URL, lowercase; the default port is dropped from neither (URLs carry it as captured).
fn origin_host(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?.to_ascii_lowercase();
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?.to_string(),
        None => authority.split(':').next()?.to_string(),
    };
    Some((
        format!("{}://{authority}", scheme.to_ascii_lowercase()),
        host,
    ))
}

/// Parts of a header or query parameter name that mark a credential.
const CREDENTIAL_PARTS: &[&str] = &[
    "token",
    "secret",
    "csrf",
    "xsrf",
    "api-key",
    "api_key",
    "apikey",
    "session",
    "signature",
    "password",
];

/// Headers whose values are credentials (besides `Cookie` / `Set-Cookie`, handled per cookie).
fn sensitive_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["authorization", "proxy-authorization"].contains(&n.as_str())
        || CREDENTIAL_PARTS.iter().any(|k| n.contains(k))
}

/// Query values that are credentials: known names (`access_token`, `code`, …) or names like a credential header's
/// (`x-algolia-api-key`, `csrf_token`).
fn sensitive_query(name: &str, value: &str) -> bool {
    let n = name.to_ascii_lowercase();
    value.len() >= MIN_ANYWHERE
        && (QUERY_NAMES.contains(&n.as_str()) || CREDENTIAL_PARTS.iter().any(|k| n.contains(k)))
}

/// `name=value` pairs of a `Cookie` header.
fn cookie_pairs(value: &str) -> impl Iterator<Item = (&str, &str)> {
    value
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .map(|(n, v)| (n.trim(), v.trim()))
}

/// Splits `path?query#fragment` into the part before the query and the query's `name=value` pairs.
fn query_pairs(url: &str) -> (&str, Vec<(&str, Option<&str>)>, &str) {
    let (url, fragment) = match url.find('#') {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    match url.split_once('?') {
        Some((head, q)) => (
            head,
            q.split('&')
                .map(|p| match p.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (p, None),
                })
                .collect(),
            fragment,
        ),
        None => (url, vec![], fragment),
    }
}

fn join_query(head: &str, pairs: &[(String, Option<String>)], fragment: &str) -> String {
    if pairs.is_empty() {
        return format!("{head}{fragment}");
    }
    let q: Vec<String> = pairs
        .iter()
        .map(|(n, v)| match v {
            Some(v) => format!("{n}={v}"),
            None => n.clone(),
        })
        .collect();
    format!("{head}?{}{fragment}", q.join("&"))
}

impl Vault {
    fn set(&mut self, slot: Slot, value: &str, who: &Attribution) {
        if value.is_empty() || value.contains(OPEN) {
            return;
        }
        if value.len() >= MIN_ANYWHERE && self.by_value.len() < MAX_VALUES {
            self.by_value.insert(value.to_string(), slot.clone());
        }
        // `Bearer <token>`: the token alone is just as secret (a server may echo it without the scheme).
        if slot.kind == Kind::Header
            && let Some((_, token)) = value.split_once(' ')
            && token.len() >= MIN_ANYWHERE
            && self.by_value.len() < MAX_VALUES
        {
            self.by_value.insert(token.trim().to_string(), slot.clone());
        }
        let entry = self.slots.entry(slot).or_insert_with(|| Entry {
            value: String::new(),
            seen: vec![],
        });
        entry.value = value.to_string();
        if entry.seen.len() < MAX_SEEN
            && !entry
                .seen
                .iter()
                .any(|a| a.page == who.page && a.owner == who.owner)
        {
            entry.seen.push(who.clone());
        }
    }

    /// Learns the secrets of an exchange: its cookies, credential headers both ways, and credential query values.
    pub fn learn(&mut self, url: &str, request: &[Header], response: &[Header], who: &Attribution) {
        let Some((origin, host)) = origin_host(url) else {
            return;
        };
        let slot = |kind, name: &str| Slot {
            kind,
            scope: if kind == Kind::Cookie {
                host.clone()
            } else {
                origin.clone()
            },
            name: if kind == Kind::Header {
                name.to_ascii_lowercase()
            } else {
                name.to_string()
            },
        };
        for h in request {
            if h.name.eq_ignore_ascii_case("cookie") {
                for (n, v) in cookie_pairs(&h.value) {
                    self.set(slot(Kind::Cookie, n), v, who);
                }
            } else if sensitive_header(&h.name) {
                self.set(slot(Kind::Header, &h.name), &h.value, who);
            }
        }
        for h in response {
            if h.name.eq_ignore_ascii_case("set-cookie") {
                if let Some((n, v)) = h.value.split(';').next().and_then(|p| p.split_once('=')) {
                    self.set(slot(Kind::Cookie, n.trim()), v.trim(), who);
                }
            } else if sensitive_header(&h.name) {
                self.set(slot(Kind::Header, &h.name), &h.value, who);
            }
        }
        let (_, pairs, _) = query_pairs(url);
        for (n, v) in pairs {
            if let Some(v) = v.filter(|v| sensitive_query(n, v)) {
                self.set(slot(Kind::Query, n), v, who);
            }
        }
    }

    /// What an agent sees instead of the secrets in this exchange's text. `plain`: values from `act.fill_secret`, saved
    /// sign-ins and password fields, also in the other forms a request sends them in ([`encodings`]: a password is
    /// any text). The vault's values came off the wire as they are sent.
    pub fn masker<'a>(&'a self, plain: &'a [String]) -> Masker<'a> {
        let secret = format!("{OPEN}secret{CLOSE}");
        let mut values: Vec<(Cow<'a, str>, String)> = self
            .by_value
            .iter()
            .map(|(v, s)| (Cow::Borrowed(v.as_str()), s.placeholder()))
            .collect();
        for v in plain.iter().filter(|v| v.len() >= 4) {
            for e in encodings(v) {
                let e = if e == *v {
                    Cow::Borrowed(v.as_str())
                } else {
                    Cow::Owned(e)
                };
                values.push((e, secret.clone()));
            }
        }
        Masker::new(values)
    }

    /// `m` with every placeholder replaced by its live value, for a request to `target` (the exchange it changes),
    /// or why it may not be: placeholders resolve only in their own slot, to the host or origin they came from, and
    /// only for whom `visible` admits one of the exchanges the secret was seen in.
    pub fn resolve(
        &self,
        m: &Modification,
        target: &str,
        visible: impl Fn(&Attribution) -> bool,
    ) -> Result<Modification, String> {
        let (origin, host) = origin_host(target).ok_or_else(|| format!("not a URL: {target}"))?;
        let value = |p: &str, kind: Kind, scope: &str, name: &str| -> Result<String, String> {
            let slot = Slot::parse(p).ok_or_else(|| format!("not a placeholder: {p}"))?;
            if slot.kind != kind || slot.scope != scope || slot.name != name {
                return Err(format!(
                    "{p} can only be sent as the {} `{}` to {}",
                    slot.kind.as_str(),
                    slot.name,
                    slot.scope
                ));
            }
            self.slots
                .get(&slot)
                .filter(|e| e.seen.iter().any(&visible))
                .map(|e| e.value.clone())
                .ok_or_else(|| format!("{p} isn't a secret this session has shown you"))
        };
        let mut out = m.clone();
        if m.method.as_deref().is_some_and(|v| v.contains(OPEN)) {
            return Err("a placeholder can't be a request method".into());
        }
        if m.body.as_deref().is_some_and(has_open) {
            return Err("placeholders can't go in a request body".into());
        }
        if let Some(url) = m.url.as_deref().filter(|u| has_open(u)) {
            let (head, pairs, fragment) = query_pairs(url);
            if has_open(head) || has_open(fragment) {
                return Err("placeholders can only be query parameter values".into());
            }
            let mut resolved = vec![];
            for (n, v) in pairs {
                if has_open(n) {
                    return Err("placeholders can only be query parameter values".into());
                }
                let v = match v {
                    // Encoded or not: an agent's URL library may have percent-encoded it.
                    Some(v) if has_open(v) => {
                        Some(value(&percent_decode(v), Kind::Query, &origin, n)?)
                    }
                    v => v.map(str::to_string),
                };
                resolved.push((n.to_string(), v));
            }
            out.url = Some(join_query(head, &resolved, fragment));
        }
        for h in &mut out.set_headers {
            if h.name.contains(OPEN) {
                return Err("a placeholder can't be a header name".into());
            }
            if !h.value.contains(OPEN) {
                continue;
            }
            h.value = if h.name.eq_ignore_ascii_case("cookie") {
                let mut pairs = vec![];
                for part in h.value.split(';') {
                    let part = part.trim();
                    match part.split_once('=') {
                        Some((n, v)) if v.contains(OPEN) => pairs.push(format!(
                            "{n}={}",
                            value(v.trim(), Kind::Cookie, &host, n.trim())?
                        )),
                        _ if part.contains(OPEN) => {
                            return Err("a cookie placeholder must be a cookie's value".into());
                        }
                        _ => pairs.push(part.to_string()),
                    }
                }
                pairs.join("; ")
            } else {
                value(
                    h.value.trim(),
                    Kind::Header,
                    &origin,
                    &h.name.to_ascii_lowercase(),
                )?
            };
        }
        Ok(out)
    }
}

/// Whether a header (by name) carries a credential: cookies, `Authorization`, and names like a token's.
pub fn credential_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("set-cookie")
        || sensitive_header(name)
}

/// Whether `text` holds a placeholder.
pub fn has_placeholder(text: &str) -> bool {
    has_open(text)
}

/// Whether `m` carries any placeholder.
pub fn carries_placeholder(m: &Modification) -> bool {
    [m.method.as_deref(), m.url.as_deref(), m.body.as_deref()]
        .into_iter()
        .flatten()
        .chain(
            m.set_headers
                .iter()
                .flat_map(|h| [h.name.as_str(), h.value.as_str()]),
        )
        .any(has_open)
}

fn has_open(t: &str) -> bool {
    t.contains(OPEN) || t.to_ascii_uppercase().contains(OPEN_ENCODED)
}

/// `%XX` sequences decoded (invalid ones, and the whole text if it isn't UTF-8 then, kept as they are).
fn percent_decode(t: &str) -> String {
    let b = t.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let pair = b
            .get(i + 1)
            .and_then(|&c| hex(c))
            .zip(b.get(i + 2).and_then(|&c| hex(c)));
        match pair {
            Some((h, l)) if b[i] == b'%' => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| t.to_string())
}

/// The forms a value takes in a request's text: as it is; percent-encoded, as a form sends it (`+` for a space)
/// and as a URL or a script does (`%20`, either case of hex); and escaped in JSON (with `\uXXXX` for what isn't
/// ASCII too). A password with a `&` or an accented letter was sent in a sign-in form unmasked.
fn encodings(v: &str) -> Vec<String> {
    let percent = |keep: &dyn Fn(u8) -> bool, plus: bool, lower: bool| -> String {
        let mut s = String::new();
        for b in v.bytes() {
            if keep(b) {
                s.push(b as char);
            } else if b == b' ' && plus {
                s.push('+');
            } else if lower {
                s.push_str(&format!("%{b:02x}"));
            } else {
                s.push_str(&format!("%{b:02X}"));
            }
        }
        s
    };
    let form = |b: u8| b.is_ascii_alphanumeric() || b"*-._".contains(&b);
    let component = |b: u8| b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b);
    let alnum = |b: u8| b.is_ascii_alphanumeric();
    let mut out = vec![
        v.to_string(),
        percent(&form, true, false),
        percent(&component, false, false),
        percent(&component, false, true),
        percent(&alnum, false, false),
    ];
    if let Ok(json) = serde_json::to_string(v) {
        let json = &json[1..json.len() - 1];
        let mut ascii = String::new();
        for c in json.chars() {
            if c.is_ascii() {
                ascii.push(c);
            } else {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    ascii.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
        out.push(json.to_string());
        out.push(ascii);
    }
    out.sort();
    out.dedup();
    out
}

/// Masks an exchange's text for an agent.
pub(crate) struct Masker<'a> {
    /// Longest first.
    values: Vec<(Cow<'a, str>, String)>,
    /// Indexes into `values` by a value's first four bytes (every value has at least four), longest first.
    by_head: HashMap<[u8; 4], Vec<usize>>,
}

impl<'a> Masker<'a> {
    fn new(mut values: Vec<(Cow<'a, str>, String)>) -> Self {
        values.retain(|(v, _)| v.len() >= 4);
        // Longest first, so a value inside a longer one doesn't split it.
        values.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
        let mut by_head: HashMap<[u8; 4], Vec<usize>> = HashMap::new();
        for (i, (v, _)) in values.iter().enumerate() {
            let b = v.as_bytes();
            by_head.entry([b[0], b[1], b[2], b[3]]).or_default().push(i);
        }
        Masker { values, by_head }
    }

    /// Known secret values anywhere in `t`, and JWT-shaped values. One pass: at each place the longest value that
    /// starts there is replaced, and the text after it is looked at next (a placeholder is never looked into).
    pub fn text(&self, t: &str) -> String {
        let b = t.as_bytes();
        let mut out = String::with_capacity(t.len());
        let (mut i, mut kept) = (0, 0);
        while i + 4 <= b.len() {
            let found = self
                .by_head
                .get(&[b[i], b[i + 1], b[i + 2], b[i + 3]])
                .and_then(|c| {
                    c.iter()
                        .map(|&k| &self.values[k])
                        .find(|(v, _)| b[i..].starts_with(v.as_bytes()))
                });
            match found {
                Some((v, p)) => {
                    // A value is whole UTF-8 and starts where its bytes match, so both ends are boundaries.
                    out.push_str(&t[kept..i]);
                    out.push_str(p);
                    i += v.len();
                    kept = i;
                }
                None => i += 1,
            }
        }
        if kept == 0 {
            return mask_jwts(t);
        }
        out.push_str(&t[kept..]);
        mask_jwts(&out)
    }

    /// Every string in `v` as [`Masker::text`] gives it (keys stay; an address is masked as text, its query left as
    /// it is): what a structured answer may show a model. A string with nothing to mask is left untouched.
    pub fn json(&self, v: &mut serde_json::Value) {
        use serde_json::Value;
        match v {
            Value::String(s) => {
                let masked = self.text(s);
                if masked != *s {
                    *s = masked;
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.json(item)),
            Value::Object(map) => map.values_mut().for_each(|item| self.json(item)),
            _ => {}
        }
    }

    /// Credential query values as their slot's placeholder; the rest of the URL through [`Masker::text`].
    pub fn url(&self, url: &str) -> String {
        let Some((origin, _)) = origin_host(url) else {
            return self.text(url);
        };
        let (head, pairs, fragment) = query_pairs(url);
        let pairs: Vec<(String, Option<String>)> = pairs
            .into_iter()
            .map(|(n, v)| {
                let v = v.map(|v| {
                    if sensitive_query(n, v) {
                        Slot {
                            kind: Kind::Query,
                            scope: origin.clone(),
                            name: n.into(),
                        }
                        .placeholder()
                    } else {
                        self.text(v)
                    }
                });
                (self.text(n), v)
            })
            .collect();
        join_query(&self.text(head), &pairs, &self.text(fragment))
    }

    /// A header of an exchange with `url`: every cookie value and credential header as its placeholder.
    pub fn header(&self, url: &str, h: &Header) -> Header {
        let Some((origin, host)) = origin_host(url) else {
            return Header::new(&h.name, self.text(&h.value));
        };
        let cookie = |n: &str| {
            Slot {
                kind: Kind::Cookie,
                scope: host.clone(),
                name: n.into(),
            }
            .placeholder()
        };
        let value = if h.name.eq_ignore_ascii_case("cookie") {
            h.value
                .split(';')
                .map(|p| match p.trim().split_once('=') {
                    Some((n, _)) => format!("{}={}", n.trim(), cookie(n.trim())),
                    None => self.text(p.trim()),
                })
                .collect::<Vec<_>>()
                .join("; ")
        } else if h.name.eq_ignore_ascii_case("set-cookie") {
            let (first, attrs) = h.value.split_once(';').unwrap_or((&h.value, ""));
            let first = match first.split_once('=') {
                Some((n, _)) => format!("{}={}", n.trim(), cookie(n.trim())),
                None => self.text(first),
            };
            if attrs.is_empty() {
                first
            } else {
                format!("{first};{}", self.text(attrs))
            }
        } else if sensitive_header(&h.name) {
            Slot {
                kind: Kind::Header,
                scope: origin,
                name: h.name.to_ascii_lowercase(),
            }
            .placeholder()
        } else {
            self.text(&h.value)
        };
        Header::new(&h.name, value)
    }
}

/// `eyJ…`.`…`.`…` (a JWT: three base64url parts, the first a JSON object) → `⟦pw:jwt⟧`.
/// Token-shaped values (JWTs) in `t` as their placeholder, without any session's known secrets.
pub fn mask_tokens(t: &str) -> String {
    mask_jwts(t)
}

fn mask_jwts(t: &str) -> String {
    if !t.contains("eyJ") {
        return t.to_string();
    }
    let b64 = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find("eyJ") {
        let (before, from) = rest.split_at(i);
        out.push_str(before);
        // Parts: run of base64url, '.', run, '.', run (the signature may be empty for "alg: none"; still masked).
        let mut end = 0;
        let mut parts = 0;
        let bytes: Vec<char> = from.chars().collect();
        let mut j = 0;
        while parts < 3 {
            let start = j;
            while j < bytes.len() && b64(bytes[j]) {
                j += 1;
            }
            if j - start < 8 && parts < 2 {
                break;
            }
            parts += 1;
            end = j;
            if parts < 3 && j < bytes.len() && bytes[j] == '.' {
                j += 1;
            } else {
                break;
            }
        }
        if parts == 3 {
            out.push_str(&format!("{OPEN}jwt{CLOSE}"));
            let consumed: usize = bytes[..end].iter().map(|c| c.len_utf8()).sum();
            rest = &from[consumed..];
        } else {
            out.push_str("eyJ");
            rest = &from[3..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(owner: &str) -> Attribution {
        Attribution {
            owner: Some(owner.into()),
            ..Default::default()
        }
    }

    fn vault() -> Vault {
        let mut v = Vault::default();
        v.learn(
            "https://api.a.test/v1/items?access_token=tok-query-123&q=x",
            &[
                Header::new("Cookie", "sid=sess-value-1; lang=en"),
                Header::new("Authorization", "Bearer bearer-value-1"),
                Header::new("Accept", "*/*"),
            ],
            &[Header::new(
                "Set-Cookie",
                "fresh=fresh-value-1; Path=/; HttpOnly",
            )],
            &who("a1"),
        );
        v
    }

    #[test]
    fn placeholders_round_trip() {
        let s = Slot {
            kind: Kind::Header,
            scope: "https://a.test:8443".into(),
            name: "authorization".into(),
        };
        assert_eq!(
            s.placeholder(),
            "⟦pw:header:https://a.test:8443:authorization⟧"
        );
        assert_eq!(Slot::parse(&s.placeholder()), Some(s));
        assert_eq!(Slot::parse("⟦pw:file:x:y⟧"), None);
    }

    #[test]
    fn agents_see_slots_not_values() {
        let v = vault();
        let m = v.masker(&[]);
        let url = "https://api.a.test/v1/items?access_token=tok-query-123&q=x";
        assert_eq!(
            m.url(url),
            "https://api.a.test/v1/items?access_token=⟦pw:query:https://api.a.test:access_token⟧&q=x"
        );
        // Credential-like names that aren't on the list (seen in the wild: a search service's key in the URL).
        assert_eq!(
            m.url("https://s.test/1/query?x-search-api-key=0123456789abcdef&agent=web"),
            "https://s.test/1/query?x-search-api-key=⟦pw:query:https://s.test:x-search-api-key⟧&agent=web"
        );
        let cookie = m.header(url, &Header::new("Cookie", "sid=sess-value-1; lang=en"));
        assert_eq!(
            cookie.value,
            "sid=⟦pw:cookie:api.a.test:sid⟧; lang=⟦pw:cookie:api.a.test:lang⟧"
        );
        let auth = m.header(url, &Header::new("Authorization", "Bearer bearer-value-1"));
        assert_eq!(auth.value, "⟦pw:header:https://api.a.test:authorization⟧");
        let set = m.header(
            url,
            &Header::new("Set-Cookie", "fresh=fresh-value-1; Path=/; HttpOnly"),
        );
        assert_eq!(
            set.value,
            "fresh=⟦pw:cookie:api.a.test:fresh⟧; Path=/; HttpOnly"
        );
        // The same values echoed anywhere else (a body, another site) show as their placeholders.
        assert_eq!(
            m.text(r#"{"you":"sess-value-1","t":"Bearer bearer-value-1"}"#),
            r#"{"you":"⟦pw:cookie:api.a.test:sid⟧","t":"⟦pw:header:https://api.a.test:authorization⟧"}"#
        );
        // The token of `Bearer <token>` alone, too.
        assert_eq!(
            m.text("echo bearer-value-1"),
            "echo ⟦pw:header:https://api.a.test:authorization⟧"
        );
        // Short values only in their own slot: "en" stays text elsewhere.
        assert_eq!(m.text("lang en"), "lang en");
    }

    #[test]
    fn secrets_are_masked_in_the_forms_a_request_sends_them() {
        let v = Vault::default();
        let plain = vec!["pässwörd&x=1 \"q\"".to_string()];
        let m = v.masker(&plain);
        for sent in [
            "pw=p%C3%A4ssw%C3%B6rd%26x%3D1+%22q%22&next=1",
            "{\"pw\":\"pässwörd&x=1 \\\"q\\\"\"}",
            "{\"pw\":\"p\\u00e4ssw\\u00f6rd&x=1 \\\"q\\\"\"}",
            "/login?pw=p%c3%a4ssw%c3%b6rd%26x%3d1%20%22q%22",
        ] {
            let masked = m.text(sent);
            assert!(masked.contains("⟦pw:secret⟧"), "{sent} → {masked}");
            assert!(!masked.contains("ssw"), "{sent} → {masked}");
        }
    }

    #[test]
    fn typed_secrets_and_jwts_are_masked() {
        let v = Vault::default();
        let plain = vec!["hunter2-typed".to_string()];
        let m = v.masker(&plain);
        assert_eq!(m.text("pw=hunter2-typed"), "pw=⟦pw:secret⟧");
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        assert_eq!(
            m.text(&format!("{{\"t\":\"{jwt}\"}}")),
            "{\"t\":\"⟦pw:jwt⟧\"}"
        );
        assert_eq!(m.text("eyJ short"), "eyJ short");
    }

    /// A structured answer: each string masked as text, keys and an address's query left as they are, and an
    /// answer with nothing to mask exactly as it was.
    #[test]
    fn json_masks_strings_and_leaves_the_rest() {
        let v = Vault::default();
        let plain = vec!["hunter2-typed".to_string()];
        let m = v.masker(&plain);
        let untouched = serde_json::json!({
            "u": "https://example.test/search?token=abc123def456&q=shoes",
            "n": 7,
            "list": ["a", {"hunter": "x"}],
        });
        let mut same = untouched.clone();
        m.json(&mut same);
        assert_eq!(same.to_string(), untouched.to_string());
        let mut answer = serde_json::json!({
            "text": "pw=hunter2-typed",
            "items": [{"alt": "hunter2-typed"}],
            "hunter2-typed": "a key stays",
            "u": "https://example.test/?token=abc123def456",
        });
        m.json(&mut answer);
        assert_eq!(
            answer,
            serde_json::json!({
                "text": "pw=⟦pw:secret⟧",
                "items": [{"alt": "⟦pw:secret⟧"}],
                "hunter2-typed": "a key stays",
                "u": "https://example.test/?token=abc123def456",
            })
        );
    }

    #[test]
    fn placeholders_resolve_only_in_their_own_slot_and_site() {
        let v = vault();
        let target = "https://api.a.test/v1/items";
        let mine = |a: &Attribution| a.owner.as_deref() == Some("a1");
        let ok = Modification {
            url: Some(
                "/v1/items?access_token=⟦pw:query:https://api.a.test:access_token⟧&page=2".into(),
            ),
            set_headers: vec![
                Header::new("Cookie", "sid=⟦pw:cookie:api.a.test:sid⟧; x=1"),
                Header::new(
                    "Authorization",
                    "⟦pw:header:https://api.a.test:authorization⟧",
                ),
            ],
            ..Default::default()
        };
        let r = v.resolve(&ok, target, mine).unwrap();
        assert_eq!(
            r.url.unwrap(),
            "/v1/items?access_token=tok-query-123&page=2"
        );
        // Percent-encoded by the agent's URL library: still its placeholder.
        let encoded = Modification {
            url: Some(
                "/v1/items?access_token=%E2%9F%A6pw%3Aquery%3Ahttps%3A%2F%2Fapi.a.test%3Aaccess_token%E2%9F%A7"
                    .into(),
            ),
            ..Default::default()
        };
        assert!(carries_placeholder(&encoded));
        assert_eq!(
            v.resolve(&encoded, target, mine).unwrap().url.unwrap(),
            "/v1/items?access_token=tok-query-123"
        );
        assert_eq!(r.set_headers[0].value, "sid=sess-value-1; x=1");
        assert_eq!(r.set_headers[1].value, "Bearer bearer-value-1");

        let refused = |m: Modification, target: &str| v.resolve(&m, target, mine).unwrap_err();
        let header = |n: &str, val: &str| Modification {
            set_headers: vec![Header::new(n, val)],
            ..Default::default()
        };
        // Another site, another header, another cookie name.
        refused(
            header("Cookie", "sid=⟦pw:cookie:api.a.test:sid⟧"),
            "https://evil.test/",
        );
        refused(
            header("X-Leak", "⟦pw:header:https://api.a.test:authorization⟧"),
            target,
        );
        refused(header("Cookie", "other=⟦pw:cookie:api.a.test:sid⟧"), target);
        refused(
            header(
                "Authorization",
                "Bearer ⟦pw:header:https://api.a.test:authorization⟧",
            ),
            target,
        );
        // Bodies, paths, methods.
        refused(
            Modification {
                body: Some("t=⟦pw:cookie:api.a.test:sid⟧".into()),
                ..Default::default()
            },
            target,
        );
        refused(
            Modification {
                url: Some("/⟦pw:cookie:api.a.test:sid⟧".into()),
                ..Default::default()
            },
            target,
        );
        refused(
            Modification {
                url: Some("/x?other=⟦pw:query:https://api.a.test:access_token⟧".into()),
                ..Default::default()
            },
            target,
        );
        // Someone who never saw it, and a slot nobody saw.
        assert!(
            v.resolve(&ok, target, |a| a.owner.as_deref() == Some("b2"))
                .is_err()
        );
        refused(header("Cookie", "nope=⟦pw:cookie:api.a.test:nope⟧"), target);
        // Without placeholders nothing changes.
        assert_eq!(
            v.resolve(&header("X-A", "1"), target, mine).unwrap(),
            header("X-A", "1")
        );
        assert!(carries_placeholder(&ok));
        assert!(!carries_placeholder(&header("X-A", "1")));
    }
}

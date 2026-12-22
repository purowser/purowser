//! Rust SDK for Purowser: drive the browser as an agent, from Rust.
//!
//! ```no_run
//! use purowser::Browser;
//!
//! let browser = Browser::connect("my-agent")?;
//! let page = browser.open("https://crates.io")?;
//! let search = page.find("searchbox", "Search")?;
//! page.type_text(&search, "serde", true)?;
//! page.press("Enter")?;
//! page.wait_text("serde")?;
//! println!("{}", page.read()?);
//! page.close()?;
//! # Ok::<(), purowser::Error>(())
//! ```
//!
//! Pages are the agent's own tabs (the user's tabs stay out of reach). Every call is one request on the
//! agent's connection to the user's browser, or to a headless session of `purowserd`. With the `async` feature,
//! [`asynchronous`] has the same API with `async fn`s for a Tokio runtime.

pub mod client;
mod mcp;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pw_protocol::RpcError;
use pw_protocol::methods::{ActionResult, Method, Node, PageInfo, TreeViewResult};
use serde_json::{Value, json};

pub use client::Endpoint;
pub use mcp::{McpCommand, McpOptions, mcp_command};
pub use pw_protocol::{self as protocol, ErrorKind};

/// A protocol error: its kind (`not_actionable`, `timeout`, …), message and details.
pub type Error = RpcError;
pub type Result<T> = std::result::Result<T, Error>;

/// What a step that sends showed before it went (`needs_confirmation`): check `preview` against the task, then make
/// the same call with `confirm` (a click: [`Page::click_confirmed`]; a request: its `confirm` field).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// What would go out, in words.
    pub preview: String,
    /// The key that lets exactly this go.
    pub confirm: String,
}

impl Held {
    /// The held step an error stands for, if it is one.
    pub fn of(e: &Error) -> Option<Self> {
        let text = |key: &str| e.data.detail.get(key)?.as_str().map(str::to_owned);
        (e.kind() == ErrorKind::NeedsConfirmation).then_some(())?;
        Some(Self {
            preview: text("preview").unwrap_or_default(),
            confirm: text("confirm")?,
        })
    }
}

/// A connection to the browser as one agent.
#[derive(Clone)]
pub struct Browser {
    client: Arc<Mutex<client::Client>>,
}

/// One of the agent's pages.
#[derive(Clone)]
pub struct Page {
    /// Its id, as the protocol names it (`p1.3`).
    pub id: String,
    browser: Browser,
}

impl Browser {
    /// The user's browser (its default profile), as `agent`. The agent's name is bound to a secret kept in
    /// `~/Library/Application Support/Purowser/agents/`, so another program can't use it.
    pub fn connect(agent: &str) -> Result<Self> {
        let profile = client::default_profile().ok_or_else(|| {
            RpcError::new(
                ErrorKind::InvalidRequest,
                "no default profile (HOME unset?)",
            )
        })?;
        Self::connect_profile(&profile, agent)
    }

    /// The browser serving `profile`, as `agent`.
    pub fn connect_profile(profile: &Path, agent: &str) -> Result<Self> {
        Self::with(client::Endpoint::Profile(profile.to_path_buf()), agent)
    }

    /// A headless session of the session daemon (`purowserd`, started if needed), as `agent`.
    pub fn connect_session(session: &str, agent: &str) -> Result<Self> {
        Self::with(
            client::Endpoint::Session {
                daemon: client::default_daemon_socket(),
                session: session.to_string(),
            },
            agent,
        )
    }

    /// Any endpoint; `agent` as given (`name` or `name:secret`), without the stored secret.
    pub fn with(endpoint: client::Endpoint, agent: &str) -> Result<Self> {
        let token = client::agent_token(agent).unwrap_or_else(|_| agent.to_string());
        let browser = Self {
            client: Arc::new(Mutex::new(client::Client::new(endpoint, token))),
        };
        // Connect now, so a browser that isn't there is reported here rather than at the first action.
        browser.call_raw("page.list", json!({}))?;
        Ok(browser)
    }

    /// One typed call (any method of [`pw_protocol::methods`]).
    pub fn call<M: Method>(&self, params: &M::Params) -> Result<M::Result> {
        self.client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .call::<M>(params)
    }

    /// One call by name with JSON parameters.
    pub fn call_raw(&self, method: &str, params: Value) -> Result<Value> {
        self.client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .call_raw(method, params)
    }

    fn typed<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let v = self.call_raw(method, params)?;
        serde_json::from_value(v).map_err(|e| {
            RpcError::new(ErrorKind::InvalidRequest, format!("unexpected result: {e}"))
        })
    }

    /// Opens a page (in the background) and waits until it loaded.
    pub fn open(&self, url: &str) -> Result<Page> {
        let info: PageInfo = self.typed("page.open", json!({ "url": url }))?;
        Ok(self.page(&info.page.0))
    }

    /// A handle for a page this agent has (from [`Browser::pages`] or an event).
    pub fn page(&self, id: &str) -> Page {
        Page {
            id: id.to_string(),
            browser: self.clone(),
        }
    }

    pub fn pages(&self) -> Result<Vec<PageInfo>> {
        let v = self.call_raw("page.list", json!({}))?;
        serde_json::from_value(v["pages"].clone()).map_err(|e| {
            RpcError::new(ErrorKind::InvalidRequest, format!("unexpected result: {e}"))
        })
    }

    /// Runs a script in the browser's sandbox (`script.run`) and returns its result.
    pub fn script(&self, source: &str, args: Value) -> Result<Value> {
        Ok(
            self.call_raw("script.run", json!({ "source": source, "args": args }))?["result"]
                .clone(),
        )
    }

    /// Runs a learned workflow; the outcome is `done`, `needs_input` or `diverged` (see the workflows guide).
    pub fn run_workflow(&self, name: &str, params: Value) -> Result<Value> {
        self.call_raw("workflow.run", json!({ "name": name, "params": params }))
    }

    /// The profile directory the browser serves, when known.
    pub fn default_profile() -> Option<PathBuf> {
        client::default_profile()
    }
}

impl Page {
    fn act(&self, method: &str, mut params: Value) -> Result<ActionResult> {
        params["page"] = json!(self.id);
        self.browser.typed(method, params)
    }

    /// The page's interactive elements and their refs.
    pub fn view(&self) -> Result<TreeViewResult> {
        self.browser.typed("tree.view", json!({ "page": self.id }))
    }

    /// The first element with `role` whose name contains `name` (ignoring case), an exact name first.
    pub fn find(&self, role: &str, name: &str) -> Result<Node> {
        let want = name.to_lowercase();
        let view = self.view()?;
        let fits: Vec<&Node> = view
            .nodes
            .iter()
            .filter(|n| n.role == role && n.name.to_lowercase().contains(&want))
            .collect();
        fits.iter()
            .find(|n| n.name.to_lowercase() == want)
            .or(fits.first())
            .map(|n| (*n).clone())
            .ok_or_else(|| {
                RpcError::new(
                    ErrorKind::RefNotFound,
                    format!("no {role} named \"{name}\" on the page"),
                )
            })
    }

    /// The page's main content as Markdown.
    pub fn read(&self) -> Result<String> {
        let v = self
            .browser
            .call_raw("tree.read", json!({ "page": self.id }))?;
        Ok(v["text"].as_str().unwrap_or_default().to_string())
    }

    /// A trusted click on an element from [`Page::view`] / [`Page::find`]. A click that sends (posts, buys,
    /// deletes) is held first: the error is `needs_confirmation`, [`Held::of`] reads what it shows, and
    /// [`Page::click_confirmed`] presses it.
    pub fn click(&self, node: &Node) -> Result<ActionResult> {
        self.act("act.click", json!({ "target": { "ref": node.node } }))
    }

    /// The click a held one showed first, with its key ([`Held::confirm`]).
    pub fn click_confirmed(&self, node: &Node, confirm: &str) -> Result<ActionResult> {
        self.act(
            "act.click",
            json!({ "target": { "ref": node.node }, "confirm": confirm }),
        )
    }

    /// Clicks into the field and types `text` (`clear`: replace what it holds).
    pub fn type_text(&self, node: &Node, text: &str, clear: bool) -> Result<ActionResult> {
        self.act(
            "act.type",
            json!({ "target": { "ref": node.node }, "text": text, "clear": clear }),
        )
    }

    /// A key on the focused element: `Enter`, `Tab`, `Escape`, `Shift+Tab`, …
    pub fn press(&self, key: &str) -> Result<ActionResult> {
        self.act("act.press", json!({ "key": key }))
    }

    /// The key a held press showed first (Enter in a form that sends, Space on its button), with its key
    /// ([`Held::confirm`]).
    pub fn press_confirmed(&self, key: &str, confirm: &str) -> Result<ActionResult> {
        self.act("act.press", json!({ "key": key, "confirm": confirm }))
    }

    pub fn navigate(&self, url: &str) -> Result<Value> {
        self.browser
            .call_raw("page.navigate", json!({ "page": self.id, "url": url }))
    }

    /// Waits (up to 10 s) until `text` is on the page.
    pub fn wait_text(&self, text: &str) -> Result<()> {
        self.browser
            .call_raw("wait.text", json!({ "page": self.id, "text": text }))
            .map(|_| ())
    }

    /// The viewport as PNG bytes.
    pub fn screenshot(&self) -> Result<Vec<u8>> {
        let v = self.browser.call_raw(
            "page.screenshot",
            json!({ "page": self.id, "format": "png" }),
        )?;
        let data = v["data"].as_str().unwrap_or_default();
        decode_base64(data)
            .ok_or_else(|| RpcError::new(ErrorKind::InvalidRequest, "screenshot: not base64"))
    }

    /// Its URL, title and loading state.
    pub fn info(&self) -> Result<PageInfo> {
        self.browser
            .pages()?
            .into_iter()
            .find(|p| p.page.0 == self.id)
            .ok_or_else(|| {
                RpcError::new(ErrorKind::InvalidRequest, format!("no page `{}`", self.id))
            })
    }

    pub fn close(&self) -> Result<()> {
        self.browser
            .call_raw("page.close", json!({ "page": self.id }))
            .map(|_| ())
    }
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = T.iter().position(|t| *t == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The same API for async code (Tokio): each call runs on the blocking pool.
#[cfg(feature = "async")]
pub mod asynchronous {
    use super::*;

    async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        tokio::task::spawn_blocking(f)
            .await
            .map_err(|e| RpcError::new(ErrorKind::EngineCrashed, e.to_string()))?
    }

    #[derive(Clone)]
    pub struct Browser(super::Browser);

    #[derive(Clone)]
    pub struct Page(super::Page);

    impl Browser {
        pub async fn connect(agent: &str) -> Result<Self> {
            let agent = agent.to_string();
            blocking(move || super::Browser::connect(&agent))
                .await
                .map(Self)
        }

        pub async fn connect_profile(profile: &Path, agent: &str) -> Result<Self> {
            let (profile, agent) = (profile.to_path_buf(), agent.to_string());
            blocking(move || super::Browser::connect_profile(&profile, &agent))
                .await
                .map(Self)
        }

        pub async fn call_raw(&self, method: &str, params: Value) -> Result<Value> {
            let (b, method) = (self.0.clone(), method.to_string());
            blocking(move || b.call_raw(&method, params)).await
        }

        pub async fn open(&self, url: &str) -> Result<Page> {
            let (b, url) = (self.0.clone(), url.to_string());
            blocking(move || b.open(&url)).await.map(Page)
        }

        pub fn blocking(&self) -> &super::Browser {
            &self.0
        }
    }

    impl Page {
        pub fn id(&self) -> &str {
            &self.0.id
        }

        pub async fn find(&self, role: &str, name: &str) -> Result<Node> {
            let (p, role, name) = (self.0.clone(), role.to_string(), name.to_string());
            blocking(move || p.find(&role, &name)).await
        }

        pub async fn click(&self, node: &Node) -> Result<ActionResult> {
            let (p, node) = (self.0.clone(), node.clone());
            blocking(move || p.click(&node)).await
        }

        pub async fn type_text(
            &self,
            node: &Node,
            text: &str,
            clear: bool,
        ) -> Result<ActionResult> {
            let (p, node, text) = (self.0.clone(), node.clone(), text.to_string());
            blocking(move || p.type_text(&node, &text, clear)).await
        }

        pub async fn press(&self, key: &str) -> Result<ActionResult> {
            let (p, key) = (self.0.clone(), key.to_string());
            blocking(move || p.press(&key)).await
        }

        pub async fn read(&self) -> Result<String> {
            let p = self.0.clone();
            blocking(move || p.read()).await
        }

        pub async fn wait_text(&self, text: &str) -> Result<()> {
            let (p, text) = (self.0.clone(), text.to_string());
            blocking(move || p.wait_text(&text)).await
        }

        pub async fn close(&self) -> Result<()> {
            let p = self.0.clone();
            blocking(move || p.close()).await
        }

        pub fn blocking(&self) -> &super::Page {
            &self.0
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64() {
        assert_eq!(super::decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(super::decode_base64("").unwrap(), b"");
    }
}

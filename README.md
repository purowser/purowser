# Purowser

[![Release](https://img.shields.io/github/v/release/purowser/purowser)](https://github.com/purowser/purowser/releases)
[![Stars](https://img.shields.io/github/stars/purowser/purowser)](https://github.com/purowser/purowser/stargazers)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black?logo=apple)](#install)
[![Apple silicon and Intel](https://img.shields.io/badge/Mac-Apple%20silicon%20%7C%20Intel-lightgrey)](#install)
[![Engine: WebKit](https://img.shields.io/badge/engine-WebKit-orange)](#why-webkit)
[![Status: alpha](https://img.shields.io/badge/status-alpha-yellow)](#)
[![Python SDK](https://img.shields.io/badge/SDK-Python-3776AB?logo=python&logoColor=white)](sdk/python)
[![TypeScript SDK](https://img.shields.io/badge/SDK-TypeScript-3178C6?logo=typescript&logoColor=white)](sdk/typescript)
[![Rust SDK](https://img.shields.io/badge/SDK-Rust-000000?logo=rust)](https://purowser.com/docs/sdks/rust/)

A native, minimal browser that people browse with and agents can drive, side by side. Built in Rust on the system's
WebKit (no Chromium): macOS today, Linux (WebKitGTK / WPE) planned.

<picture>
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/images/demo-still-dark.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/demo-still-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/demo-dark.webp">
  <img src="docs/images/demo-light.webp" width="900" alt="Paw, the built-in assistant, is asked to order the coffee a note describes. It opens the shop in a tab of its own, picks the coffee, fills in the delivery form field by field, and shows what would be sent before it presses Place order. After a yes, the order is placed.">
</picture>

*Paw orders coffee from a note, shown at about twice the speed. It works in its own tab, and waits for a yes before
it sends the order. (A practice shop: nothing is sold there.)*

- **One browser, two kinds of tabs.** Your tabs stay yours; an agent works in its own background tabs with your
  sign-ins, without taking your keyboard, your pointer or your screen. You can watch any of them, or lend one of
  yours for a while.
- **See what an agent sees.** The Agent Inspector puts a page beside the list an agent gets of it: its links, buttons
  and fields with their numbers, and the answer itself, word for word
  ([guide](https://purowser.com/docs/agents/inspector/)).
- **Agents act like a person.** Trusted input with a hand's timing, the wheel, a real window frame and focus; requests
  leave as the system browser's do ([D-44](docs/decisions/0044-what-a-page-can-tell.md) says what a page can tell).
- **Fewer round trips.** An agent can do a task's steps in one script (`run_script`); answers are compact semantic
  trees with stable refs, and deltas after an action.
- **Learned workflows.** A task done once can be saved and run again quickly, with its data requests
  ([guide](https://purowser.com/docs/agents/workflows/)).
- **Built in, not bolted on.** An assistant (Paw) in the window, saved sign-ins agents use without seeing a password,
  approvals for anything hard to undo, a journal of every action.
- **Every client.** MCP (`purowser-mcp`), a command line (`pw`), and SDKs for Python, TypeScript and Rust, all on one
  documented protocol ([reference](docs/reference/protocol.md)). Agents built in a framework take the MCP server
  through the SDKs, with its tools and instructions there from the first request: a Pydantic AI capability, a
  LangChain middleware, a Pi extension ([guide](https://purowser.com/docs/sdks/frameworks/)).

**Documentation: [purowser.com/docs](https://purowser.com/docs/)** (its pages are in [docs/site/pages](docs/site/pages/); `cargo xtask docs`
builds them) · Design language: [docs/design.md](docs/design.md) · Decisions: [docs/decisions/](docs/decisions/)

## Install
[Download Purowser](https://github.com/purowser/purowser/releases/latest/download/Purowser.dmg), open the file and drag
Purowser to Applications. It needs macOS 14 or newer, on Apple silicon or Intel. This is an alpha: young, used every
day, and changing fast. It says when there is a new version, and installs it when you agree.

Or with Homebrew:
```sh
brew install purowser/tap/purowser
```

## Quick start for agents
Turn on **Purowser → Allow Agent Control**. Then, from any of these:

```sh
# MCP (Claude Code, and any MCP client)
claude mcp add purowser -- /Applications/Purowser.app/Contents/MacOS/purowser-mcp --agent claude

# Command line
/Applications/Purowser.app/Contents/MacOS/pw open https://example.com
```

```python
from purowser import Browser            # sdk/python, standard library only

with Browser(agent="my-bot") as browser:
    page = browser.open("https://duckduckgo.com")
    page.type(page.find("combobox"), "rust webkit", submit=True)
    print(page.read()[:500])
```

```ts
import { Browser } from "purowser";     // sdk/typescript, Node 22.6+

const browser = await Browser.connect({ agent: "my-bot" });
const page = await browser.open("https://duckduckgo.com");
await page.type(await page.find("combobox"), "rust webkit", { submit: true });
console.log((await page.read()).slice(0, 500));
browser.close();
```

Rust: [`purowser`](https://purowser.com/docs/sdks/rust/). Every client speaks the same JSON-RPC protocol over a local socket;
several calls can be in flight on one connection.

A step that sends something (posts, buys, deletes) is held first: the call answers `needs_confirmation` with what
would go out, and goes through with the key that answer gives. Each client has the pattern in its own README; by
default the browser then asks you before it lets the step go.

## Build and run
Building it needs macOS 14 or newer with the Xcode command line tools, Rust (pinned in `rust-toolchain.toml`) and
`cargo-deny`.
```sh
cargo xtask run                 # debug bundle, opens a window
cargo xtask run --release       # optimized bundle
cargo xtask run -- https://example.com --profile /tmp/pw-profile
cargo xtask bundle --release    # target/release/Purowser.app
cargo xtask dist                # for Apple silicon and Intel, signed with the Developer ID, notarized DMG in target/release
cargo xtask dist --local        # the same packaging, signed with this Mac's identity, not notarized
```
Making a release (the signed and notarized DMG, the update feed, the version's format):
[docs/guides/releasing.md](docs/guides/releasing.md).

The default profile lives in `~/Library/Application Support/Purowser/default` (session, bookmarks, logs). One app
instance per profile.

Interface language: **Settings → Language** (System follows the Mac's language when there is a pack for it; the choice takes effect when Purowser opens again). Every pack in `locales/` is built in: English (`en.lang`, the reference), Spanish (`es.lang`) and Turkish (`tr.lang`). Any other language is a `<language>.lang` file of the user's own in `~/Library/Application Support/Purowser/languages`; **Add Language…** in the list asks which one and copies what an agent needs to write it. `PUROWSER_UI_LANG=<code>` overrides it for one run (test runs use English). What macOS itself adds (some menu items, the page menu's engine items, the camera and microphone prompts) stays in English, and pages keep the Mac's language.

## Agent control
Turn on **Purowser → Allow Agent Control** (remembered per profile), or start with `--control` / `PUROWSER_CONTROL=1` for one run: the browser serves the control protocol ([docs/design/protocol-v0.md](docs/design/protocol-v0.md), schema in `schema/protocol.json`) on a private Unix socket whose path is written to `<profile>/control-socket`. Agents only see and act on tabs they opened; those run in the background without taking the user's focus. Turning the setting off drops connected agents.

Separate headless sessions (each with its own profile and an invisible engine host) come from the session daemon: run `Purowser.app/Contents/MacOS/purowserd`, then `session.create` / `session.attach` on `$TMPDIR/pw/daemon.sock`.

A page an agent acts in gets what a page a person acts in gets: a window with a frame, the keyboard, a pointer that travels to its target, presses and keys that take a hand's time, the wheel, and the engine's own (trusted) events; its requests leave as Safari's do ([D-44](docs/decisions/0044-what-a-page-can-tell.md) says what, how, and what remains). How long an agent's input takes is its pace: `quick` (the default: a practised hand), `person`, or `instant` (nothing waits: for measuring the browser, and for sites of your own). An agent asks for its own when it connects (`pace` in `hello`; `--pace` for `pw` and `purowser-mcp`; `pace=` in the Python SDK); `PUROWSER_PACE` sets the browser's for the agents that don't.

From a terminal: `Purowser.app/Contents/MacOS/pw open https://example.com`, then `pw view <page>`, `pw type <page> <ref> "text" --enter`, `pw read <page>` (`pw help` for the rest; `--session <id>` for a daemon session).

MCP clients connect through `purowser-mcp`:
```sh
cargo build --release -p pw-mcp
claude mcp add purowser -- "$PWD/target/release/purowser-mcp" --agent claude
```
By default the model is given a few tools and does a task's steps in one script (`run_script`: the fewest requests, and the shortest tool list). `--tools core` gives it one tool per action instead (pages, elements, actions, forms, drag and drop, waiting, screenshots, sign-ins). Either way it turns on other groups when a task needs them (`more_tools`: research, workflows, network, files, tabs, notes, credentials), and some come on by themselves: a site with saved workflows, a third page read, a refused user's tab. `--tools all` or e.g. `--tools core,workflows` lists them from the start.

## Security
What an agent can and can't do through the protocol:
- It sees and acts on its own tabs only, and a tab of yours only after you say yes (or a copy of it). It can't list
  your tabs, read your history or bookmarks, or close a tab of yours.
- It never sees a password: it asks the browser to type a saved one, and only on that site's page. Your own saved
  passwords are open to it only where you share them.
- A payment card or a one-time code is yours to fill in. What you type there is not shown back to it: not in what it
  reads of the page, not in a picture of it, and a card number not in the request that carries it.
- It reads only its own journal and events, never another agent's.
- Its tabs share your profile's sign-ins: that is the point of a browser for agents. Per site you choose what it may
  do (allow, ask, read only, block).
- A step that is hard to undo waits for your yes: a press or a key that posts, buys or deletes, a request the agent
  sends itself, a page loaded again that would send its form again, a yes to the page's own "are you sure?". The
  agent is shown what would go out first; you are asked about the same thing ([guide](https://purowser.com/docs/agents/sends/)).
- Taking your profile's cookies elsewhere (`session.export`) asks you first.

What it can't protect against: a program that runs as your macOS user without a sandbox can read the profile's files
directly (history, the journal, the engine's cookie store). Saved passwords are sealed with a key in your Keychain.
Run agents you don't trust in a sandbox that keeps them out of `~/Library`. The whole picture:
[Security](https://purowser.com/docs/agents/security/).

Found a hole? [SECURITY.md](SECURITY.md) says how to report it without a public issue.

## Questions
- **<a id="why-webkit"></a>Why WebKit and not Chromium?** The system's engine is already on every Mac, kept up to date
  by the system, and what Safari users see; a browser built on it is small and native. Site
  compatibility is the system browser's.
- **Can I drive it with the DevTools protocol (CDP)?** Not yet. A compatibility layer is planned; for now the
  protocol, MCP, the CLI and the SDKs are the ways in.
- **Why not an extension for an existing browser?** An agent needs its own tabs that don't take your focus, input a
  page can't tell from a person's, and approvals and a journal in the browser itself: things an extension can't do.
- **Intel Macs?** Yes: one download runs on both kinds. It is tested on Apple silicon, the Intel half through
  Rosetta; if something is off on an Intel Mac, please open an issue.

## Tests
```sh
cargo xtask check               # fmt, clippy (with and without test hooks), unit + property tests, cargo-deny
cargo xtask it                  # integration tests: drives the real app through test hooks (serial)
cargo xtask stress <ID…|all>    # stress / soak scenarios on the optimized `profiling` build; reports in reports/stress/
cargo xtask schema              # regenerate schema/protocol.json, the reference and the SDKs' types after changing pw-protocol
cargo xtask skill               # copy the skill (.agents/skills/purowser/SKILL.md) into both SDK packages after changing it
cargo xtask sweep               # what earlier builds left in target/ that no command used for a week (compile caches: for six hours); --delete removes it
```
The commands that build remove such leftovers on their own afterwards (never more than half of a build folder at once).

Want to change something? [CONTRIBUTING.md](CONTRIBUTING.md) is short.

## Layout
```
crates/pw-core      platform-independent model: tabs, address resolution, suspension policy, session, bookmarks
crates/pw-macos     the macOS app (AppKit + WKWebView via objc2)
crates/pw-i18n      build-time language packs
crates/pw-version   the version and the commit a build is made from
crates/pw-hooks     test hook protocol (never compiled into release builds)
crates/pw-protocol  control protocol types (JSON-RPC 2.0); source of schema/protocol.json
crates/pw-mcp       MCP server (`purowser-mcp`) bridging MCP clients to the control socket
crates/pw-daemon    session daemon (`purowserd`, in the app bundle): headless sessions, each its own engine host
crates/pw-cli       `pw` command line client (in the app bundle)
sdk/python          Python client (`purowser` package, stdlib only)
sdk/typescript      TypeScript client (`purowser` package, Node 22.6+, no dependencies)
crates/pw-stress    fixture server, integration tests, stress runner
xtask/              cargo xtask commands
```

## License
[Apache License 2.0](LICENSE)

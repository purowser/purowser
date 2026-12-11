# Purowser

A native, minimal browser (no Chromium) that people browse with and agents can control. macOS (WKWebView) today; Linux (WebKitGTK / WPE) planned.

- Design language: [docs/design.md](docs/design.md)
- Decisions: [docs/decisions/](docs/decisions/) · Guides: [docs/guides/](docs/guides/) · Protocol: [docs/reference/](docs/reference/)

## Requirements
- macOS 14 or newer, Xcode command line tools
- Rust (pinned in `rust-toolchain.toml`), `cargo-deny`

## Build and run
```sh
cargo xtask run                 # debug bundle, opens a window
cargo xtask run --release       # optimized bundle
cargo xtask run -- https://example.com --profile /tmp/pw-profile
cargo xtask bundle --release    # target/release/Purowser.app
cargo xtask dist                # signed with the Developer ID, notarized DMG in target/release
cargo xtask dist --local        # the same packaging, signed with this Mac's identity, not notarized
```
`dist` needs a Developer ID Application certificate in the keychain and notarization credentials stored as
`purowser-notary` (`xcrun notarytool store-credentials purowser-notary --apple-id … --team-id …`).
The default profile lives in `~/Library/Application Support/Purowser/default` (session, bookmarks, logs). One app instance per profile.

Interface language: **Settings → Language** (System follows the Mac's language when there is a pack for it; the choice takes effect when Purowser opens again). Every pack in `locales/` is built in: English (`en.lang`, the reference) and Turkish (`tr.lang`). `PUROWSER_UI_LANG=<code>` overrides it for one run (test runs use English). What macOS itself adds (some menu items, the page menu's engine items, the camera and microphone prompts) stays in English, and pages keep the Mac's language.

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

## Tests
```sh
cargo xtask check               # fmt, clippy (with and without test hooks), unit + property tests, cargo-deny
cargo xtask it                  # integration tests: drives the real app through test hooks (serial)
cargo xtask stress <ID…|all>    # stress / soak scenarios on the optimized `profiling` build; reports in reports/stress/
cargo xtask schema              # regenerate schema/protocol.json after changing pw-protocol types
```

## Layout
```
crates/pw-core      platform-independent model: tabs, address resolution, suspension policy, session, bookmarks
crates/pw-macos     the macOS app (AppKit + WKWebView via objc2)
crates/pw-i18n      build-time language packs
crates/pw-hooks     test hook protocol (never compiled into release builds)
crates/pw-protocol  control protocol types (JSON-RPC 2.0); source of schema/protocol.json
crates/pw-mcp       MCP server (`purowser-mcp`) bridging MCP clients to the control socket
crates/pw-daemon    session daemon (`purowserd`, in the app bundle): headless sessions, each its own engine host
crates/pw-cli       `pw` command line client (in the app bundle)
sdk/python          Python client (`purowser` package, stdlib only)
crates/pw-stress    fixture server, integration tests, stress runner
xtask/              cargo xtask commands
```

## License
[Apache License 2.0](LICENSE)

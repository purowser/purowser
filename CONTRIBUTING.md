# Contributing

## A problem, or an idea
Open an [issue](https://github.com/purowser/purowser/issues). For a problem, say what you did, what happened, what you
expected, and the version (**Purowser → About Purowser**). A page that shows it helps most, as small as it gets.
A security hole doesn't go there: see [SECURITY.md](SECURITY.md).

Before a larger change, open an issue and say what you have in mind. Some things are left out on purpose, and
[the design decisions](docs/decisions/) say why: there are no Chrome-style extensions, for one.

## Build it
macOS 14 or newer, the Xcode command line tools, Rust (pinned in `rust-toolchain.toml`) and `cargo-deny`.

```sh
cargo xtask run                 # a debug build, opens a window
```

Run it through the app bundle, as this does, never the bare binary: the system treats the two differently.

## Test it
```sh
cargo xtask check               # formatting, lints, unit tests, licences: has to pass
cargo xtask it -- <name>        # one integration test, or all of them without a name
```

The integration tests drive the real app. Their windows stay out of sight, and each test has a profile of its own, so your
bookmarks and sign-ins aren't touched. Run one set at a time, and build nothing meanwhile: several of them measure time.

A change of behaviour comes with a test that fails without it.

After some changes, files have to be made again. `cargo xtask check` says so where it can:

| You changed | Run |
|---|---|
| the protocol (`crates/pw-protocol`) or an MCP tool | `cargo xtask schema` |
| the skill (`.agents/skills/purowser/SKILL.md`) | `cargo xtask skill` |
| a command, a setting, an error or a page of the documentation | `cargo xtask docs` |

## What the code keeps to
- **English** everywhere: code, comments, messages, commits. The one exception is the language packs.
- **No text for the interface in the code.** Add a key to `locales/en.lang`, `es.lang` and `tr.lang`, and call
  `pw_i18n::YOUR_KEY()`.
- **macOS 14 has to work.** Ask at run time before using anything newer, and have another way.
- **Licences.** Purowser is under the Apache License 2.0, and so is what you send. No code from GPL or AGPL projects;
  `cargo deny` refuses such dependencies.
- **Nothing that reports on the user.** The app sends no usage data.

## A language
Purowser comes in English, Spanish and Turkish. For any other, **Settings → Language → Add Language…** makes a file of your
own, and the app uses it without a build.

## Send it
One change for one pull request. The title is a plain sentence that says what is different now; the text says what was
wrong before.

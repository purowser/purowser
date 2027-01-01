---
title: Install
description: "Purowser runs on macOS 14 or newer, on Apple silicon and on Intel."
icon: dl
---
1. Download [Purowser.dmg](https://github.com/purowser/purowser/releases/latest/download/Purowser.dmg).
2. Open the file and drag Purowser to Applications.
3. Open Purowser from Applications.

Or with Homebrew, which does the first two steps:

```sh
brew install purowser/tap/purowser
```

!!! note "This is an alpha"
    Purowser is young, used every day, and changing fast. It is tested on Apple silicon, and the Intel half through Rosetta. If something is off on an Intel Mac, choose **About Purowser → Report a Problem**.

## Bring your bookmarks and history

Choose **File → Import from Another Browser…**, or the same row in Settings. Purowser finds the other browsers on the Mac and adds their bookmarks and history to yours. Nothing in the other browser changes, and what you already have isn't added twice.

It reads Chrome, Edge, Brave, Arc, Vivaldi, Chromium, Firefox and Safari.

Safari keeps its own where only apps with Full Disk Access can read them. To import from it, allow Purowser in **System Settings → Privacy & Security → Full Disk Access**, then import again.

**Undo Import** takes away what the import added, all but what you changed or visited since.

Passwords come another way, from an exported file: see [Passwords](passwords.md#bring-them-from-another-browser).

## Updates

Purowser says when there is a new version, and installs it when you agree. To look yourself, choose **Purowser → Check for Updates…**.

An update installs only when it is signed with the update key and its code signature matches the copy you have. Installing quits Purowser and opens the new version, so agents that were connected connect again.

That is the same for a copy Homebrew installed.

## Where it keeps things

Your profile is a folder: `~/Library/Application Support/Purowser/default`. It holds the session, the bookmarks, the settings and the logs. **About Purowser** shows it, with **Show in Finder**.

One copy of the app runs per profile. To open a second one, [give it another profile](../reference/options.md#profile).

Saved passwords are sealed with a key in your macOS Keychain, so the folder never holds them in plain text.

## Build it yourself

You need macOS 14 or newer with the Xcode command line tools, Rust and `cargo-deny`.

```sh
git clone https://github.com/purowser/purowser
cd purowser
cargo xtask run                 # a debug build, opens a window
cargo xtask bundle --release    # target/release/Purowser.app
```

A build of your own has no updater.

# D-58: Updates

- Status: Decided (built)

## Context
A copy installed from the DMG has to learn about a newer version, fetch it and install it, safely, without
disturbing the user or an agent working in it. Writing an updater means a feed, a signature, replacing the app while
it runs, relaunching it and surviving a broken download: the parts an established updater has hardened over years.

## Decision
**Purowser updates itself with Sparkle 2, in builds made for distribution only.**

- `cargo xtask dist` puts Sparkle's framework (a pinned release, its checksum checked) in the bundle, with its
  licence, and the feed address and the update key's public half in Info.plist; its XPC services, which only a
  sandboxed app needs, are left out. The nested code is signed inside out, as its documentation orders.
- The framework is loaded when the app starts, never linked: a build without it (every development and test build)
  starts as before, with no updater and no menu item. It is never started in a browser nobody watches.
- Sparkle checks the feed on its own schedule and says when there is a newer version; nothing installs until the
  user agrees (automatic install is off). "Check for Updates…" in the app menu checks at once.
- An update is accepted only when it is signed with the update key and its code signature matches the installed
  copy's. The key's private half stays in the maintainer's keychain.
- The feed is the `appcast.xml` of the product's latest release, next to its DMG.

## Consequences
- Tried with two builds and a feed of their own: the newer one was found, downloaded, verified and installed in
  place; one with a wrong signature was refused ("improperly signed") and the installed copy stayed as it was.
- Only a build signed with the Developer ID loads the framework: the hardened runtime refuses one signed by another
  team, so a locally signed build has no updater.
- A version is the core number in `Cargo.toml` and the day of the commit built (`0.1.0-20261221`, the bundle's short
  version). The build number (`CFBundleVersion`), which the updater compares, is the same with a dot for the hyphen
  (`0.1.0.20261221`): its comparison ignores what follows a hyphen, so two days of one core would read as one
  version. A second release on the same day bumps the core.
- The feed answers nothing while the repository is private; installed copies find their first update once it is
  public.
- Installing quits the app and opens the new version: agents connected to it reconnect.

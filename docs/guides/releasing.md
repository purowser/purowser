# Making a release

```sh
cargo xtask dist                # for Apple silicon and Intel, signed with the Developer ID, notarized DMG in target/release
cargo xtask dist --local        # the same packaging, signed with this Mac's identity, not notarized
```

## What `dist` needs
- Both kinds of Mac as Rust targets (`rustup target add x86_64-apple-darwin` on Apple silicon).
- A Developer ID Application certificate in the keychain.
- Notarization credentials stored as `purowser-notary`
  (`xcrun notarytool store-credentials purowser-notary --apple-id … --team-id …`).

## The version
A version is the core number in `Cargo.toml` and the day of the commit built: `0.1.0-20261221`. A release's tag and
title are `v0.1.0-20261221`. The updater compares core and day (`0.1.0.20261221`), so a second release on the same
day bumps the core.

## The updater
A `dist` build carries the updater (Sparkle 2, fetched once and checked against its pinned checksum). It checks the
feed of the product's latest release (`appcast.xml` next to the DMG) and installs an update the user agrees to. Only
a build signed with the Developer ID loads it (the hardened runtime refuses a framework of another team); a
`--local` build has none.

## The steps, all from the same commit
1. `cargo xtask dist`.
2. `cargo xtask appcast target/release/Purowser-<version>.dmg --url <the DMG's address in the release>` (signs the
   feed with the update key in the keychain).
3. Tag the commit `v<version>`.
4. Attach `appcast.xml` and the DMG to the release, the DMG renamed `Purowser.dmg`: the download link asks the
   latest release for that name.
5. Once the release is public, put its version and the DMG's SHA-256 into `Casks/purowser.rb` of
   [the Homebrew tap](https://github.com/purowser/homebrew-tap).

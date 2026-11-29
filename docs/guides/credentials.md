# Saved sign-ins for agents (D-41)

Agents sign in with saved sign-ins without ever seeing a password. The browser types it, and only on a page of that site.

## Three vaults
- **An agent's own vault.** What an agent saves (`credential.add`) is its own. Only that agent lists it, fills it or removes it, and using it needs no grant.
- **The agents' shared vault.** Sign-ins every agent sees. Using one needs the user's leave for that agent and site. Only the user adds or removes them.
- **The user's saved passwords**, only when the user shares them (below), and with the same grants as the shared vault.

The same username in several vaults resolves to the agent's own first, then the shared vault, then the user's.

## For the user
```sh
pw credential-add github.com alice                  # into the agents' shared vault; asks for the password, without showing it
pw --agent my-agent credential-add github.com alice   # into my-agent's own vault
pw credentials                                      # the shared vault (no passwords); with --agent, that agent's view
pw credential-grant my-agent github.com             # let an agent use the shared one (headless sessions, or ahead of time)
pw credential-remove github.com alice               # from the shared vault; with --agent, from that agent's own
```
- **Sealed, with one key in the Keychain.** Each sign-in is a record in the profile's `credentials.json`: its site and username in plain text, its password sealed (AES-256-GCM) with the profile's key. The key is one macOS Keychain item per profile, "Purowser Passwords Key", named in `secret-key.json` (which never holds the key). Until Purowser is signed with a Developer ID, macOS asks once after each update before Purowser may use the key again. Each record names its owner (none for the shared vault), and the owner is sealed with the password: a record whose owner is edited in the file doesn't open. Who may use a shared sign-in is in `credential-grants.json`.
- **Agents apart.** Agents are told apart by their claimed identities (`name:secret`). The secrets are files of your macOS user (`~/Library/Application Support/Purowser/agents`), so the vaults keep agents that use Purowser apart. They don't stop a program that runs as you and reads another agent's secret.
- **Leave.** For the shared vault and the user's passwords: in the browser window, an agent's first use for a site asks in the agent bar ("… asks to sign in to github.com"). Allowing it is remembered. Only the user grants: `pw credential-grant` writes the grants file directly, and no protocol method can grant.
- **Masking.** A saved password that shows up in traffic agents can see is masked like any other secret (D-39).
- **Changes.** An agent saves into and removes from its own vault without a question: the `own-sign-ins` approval is `allow` by default. Changes to the shared vault ask in the browser window ("… that every agent may see"): `shared-sign-ins` is `ask`. You choose both, and the first use of a shared sign-in (`sign-in`), in [Agent approvals](approvals.md). A headless session has no user and its sign-ins are its agents': there `ask` needs no question. Every change is in the journal, without the password.

## The user's own saved passwords
The passwords the user saves while browsing (Purowser → Passwords…) are a store of their own, apart from this vault. Agents never reach them unless the user shares them:
- in the browser: Settings → Passwords → **Share saved passwords with agents**;
- for the daemon's sessions: `purowserd --share-passwords-with-agents` (each session's host gets the flag and uses the user's default profile's store).

Shared, they join an agent's sign-ins under the same rules: the grant per (agent, site) comes first, so before it the agent learns no username of that site (`credential.list` leaves the site out; `act.fill_credential` asks the user first, or is `forbidden` in a headless session). The browser types the value, and the agent never sees it.

## For agents
- `credential.list` (MCP `credentials`): sites and usernames, each with its `vault` (`own`, `agents`, `user`) and whether you may use it (`granted`; always for your own). The user's shared passwords show only where you are granted.
- `credential.add` (MCP `save_sign_in`) with `site`, `username`, `password`: into your own vault, for a password you already know (an account you made); with `shared`, into the agents' shared one. `credential.remove` the same way.
- `act.fill_credential` (MCP `sign_in_field`) with `field`: `username` or `password`:
  - `site` defaults to the page's site;
  - `username` is needed only when the site has several saved sign-ins.

  The browser types the value into the target.

A password goes only into a password field (`not_actionable` otherwise), and its value is never read back from it, even if the site turns the field into a text box. `act.press` with ⌘V is refused unless the user lets agents use the Mac clipboard, and always while the clipboard holds something copied as concealed.

Refused (`forbidden`):
- on a page of another site (`github.com.evil.example` doesn't get `github.com`'s password);
- a password on a page that isn't secure (not https, and not a local address), before anyone is asked;
- headless, without the user's grant;
- when the user declines.

The journal records the action without the value. A 2FA code that follows the sign-in goes to the challenge handler ([challenges](challenges.md)).

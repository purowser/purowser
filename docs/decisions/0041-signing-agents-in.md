# D-41: Signing agents in

- Status: Decided

## Context
Signing agents in. Options considered: the user signs in for them / agents get passwords / a vault the browser types from.

## Decision
**Decided (2026-10-25):** a vault. Passwords live in the macOS Keychain per profile and are typed by the browser (`act.fill_credential`), only on a page of the credential's site, for an agent the user allowed for that site. The first use asks in the GUI and is remembered; headless needs `pw credential-grant`. No protocol method grants. Agents never see a password, and the journal records the action without it. Saved passwords are masked in traffic (D-39)

## Amended 2026-11-26: each agent's own vault, and a shared one
- **Own vault.** A sign-in an agent saves (`credential.add`) is its own.
  - Only that agent lists it, fills it or removes it.
  - Using it needs no grant, in the GUI or headless.
  - Saving and removing need no question by default: the `own-sign-ins` approval (D-42) is `allow`. The user can
    make it `ask` or `refuse`.
- **The agents' shared vault.** Sign-ins with no owner.
  - Every agent lists them. Using one needs the user's leave for that agent and site, as above (the `sign-in`
    approval, D-42).
  - Only the user adds or removes them: `credential.add` / `credential.remove` with `shared` ask in the browser
    window, and `pw credential-add` (the CLI's own agent, `pw`) saves into it. With `--agent <name>`, the CLI saves
    into that agent's own vault.
  - A headless session keeps the rule above: it has no user, and its sign-ins are its agents'.
- **The user's saved passwords** join only when the user shares them, with grants as above.
- **Bound to its owner.** The owner is part of the sealed value's associated data. A record whose owner is
  edited in `credentials.json` doesn't open: no record moves to another agent, or from shared to own (skipping the
  grant).
- **The boundary.** Agents are told apart by their claimed identities (`name:secret`, G2-18). The secrets are files
  of the same macOS user (`~/Library/Application Support/Purowser/agents`). So the vaults separate agents that use
  Purowser's protocol; they don't stop a program that runs as the user and reads another agent's secret.

## Source and evidence
Goal: fully automated agents

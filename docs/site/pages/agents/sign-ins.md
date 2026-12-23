---
title: Saved sign-ins
description: "Agents sign in with saved sign-ins and never see a password. The browser types it, and only on that site."
icon: key
---
## Three places a saved sign-in can be

| Vault | Whose | Who can use it |
|---|---|---|
| the agent's own | what one agent saved | that agent, without asking |
| the agents' shared one | what you put there for agents | an agent you allowed, on that site |
| your own passwords | what you saved while browsing | nobody, until you [share them](#share-your-own-passwords). Then as above |

When the same username is in several, the agent's own comes first, then the shared one, then yours.

## Give agents a sign-in

```sh
# Into the shared vault. It asks for the password without showing it
pw credential-add github.com alice

# Into my-agent's own vault
pw --agent my-agent credential-add github.com alice

# What is there, without passwords. With --agent, what that agent sees
pw credentials

# Take it out again
pw credential-remove github.com alice
```

The first time an agent uses a shared one on a site, the bar asks you: *… asks to sign in to github.com*. Your yes is remembered for that agent and that site.

To say yes ahead of time, or for a browser no one watches:

```sh
pw credential-grant my-agent github.com
```

Only you can grant. The command writes the file itself, and no protocol method can.

## Share your own passwords

The passwords you save while browsing are kept apart from these. Agents never reach them unless you turn it on:

- **In the browser:** **Settings → Passwords → Share saved passwords with agents**.
- **For headless sessions:** `purowserd --share-passwords-with-agents`. The sessions then use your default profile's passwords.

Then the same rule holds as for the shared vault: your yes, for each agent and site. Until you give it, the agent doesn't even learn which username you have there.

## When a password isn't typed

The agent gets `forbidden`:

- on a page of another site. `github.com.evil.example` doesn't get the password of `github.com`;
- on a page that isn't secure (not https, and not an address on this Mac), before you are asked;
- in a browser no one watches, without your grant;
- when you say no.

A password goes only into a password field, else the answer is `not_actionable`. It is never read back from the field, even if the site turns it into a text box.

An agent can't paste one either. <kbd>⌘ V</kbd> is refused unless you let agents use the Mac clipboard, and always while the clipboard holds something copied as secret.

## Who may change what

| Change | Setting | Default |
|---|---|---|
| an agent saves into, or removes from, its own vault | `own-sign-ins` | allow |
| an agent changes the shared vault | `shared-sign-ins` | ask |
| an agent uses a shared sign-in for the first time | `sign-in` | ask |

You choose them on [Approvals](approvals.md). A headless session has no one to ask and its sign-ins are its agents', so there `ask` lets the first two through.

Every change is in the journal, without the password.

## How they are kept

- **Sealed.** The file `credentials.json` holds the site and the username in plain text, and the password sealed with AES-256-GCM.
- **The key** is an item in your macOS Keychain, *Purowser Passwords Key*, one for each profile. The file `secret-key.json` names it, and never holds it.
- **The owner is sealed in.** Each record says whose it is, and that is sealed with the password. A record whose owner was edited in the file doesn't open.
- **Your grants** are in `credential-grants.json`.
- **In traffic** an agent reads, a saved password is masked like any other secret.

In a build you made yourself, macOS asks once after each new build before Purowser may use the key again.

Agents are told apart by a name and a secret. The secrets are files of your macOS user, in `~/Library/Application Support/Purowser/agents`. That keeps the vaults of agents apart that use Purowser. It doesn't stop a program that runs as you and reads another agent's file.

## For agents

| Call | MCP tool | What it does |
|---|---|---|
| `credential.list` | `credentials` | the sites and usernames, each with its `vault` (`own`, `agents` or `user`) and whether you may use it (`granted`) |
| `credential.add` | `save_sign_in` | saves a sign-in you already know, for an account you made. With `shared`, into the agents' shared vault |
| `credential.remove` | `credentials` | takes one out, the same way |
| `act.fill_credential` | `sign_in_field` | types the `username` or the `password` into a field |

`act.fill_credential` takes the page's site when you name none. It needs a `username` only when the site has several sign-ins.

A frame of another site gets that site's sign-in: a provider's sign-in form inside a shop's page, for example.

The journal records the step without the value. When a one-time code follows the sign-in, that is a [check](checks.md).

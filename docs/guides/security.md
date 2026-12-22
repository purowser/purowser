# Security

Agents work in Purowser signed in as you. This page says what keeps them to what you allow, where each rule is
enforced, and what is out of its reach. Each point links to the decision that records it.

## Who is who
- **You**: the person using the windows.
- **Agents**: programs that connect to the browser's control socket (the MCP server, the SDKs, `pw`). The socket is a
  Unix socket only your macOS account can open. An agent is known by its name: the first client to give a name with
  a secret claims it in the profile, and later connections need the same secret
  ([D-54](../decisions/0054-agent-names.md)).
- **Paw**, the built-in assistant: an agent like the others, under a name the browser keeps for it. Its calls pass
  the same checks, and it never types into a password, payment card or one-time code field.
- **Web pages**: what sites run in your tabs and in the agents' tabs.

## Your tabs and the agents' tabs
- Every tab has an owner. An agent sees and acts on its own tabs only: it can't list your tabs, read your history or
  bookmarks, or close a tab of yours. It works in a tab of yours only with your yes (unless you set that question to
  allow), for a limited time and until you take it back; a copy of your tab is the usual way
  ([D-29](../decisions/0029-human-agent-tab-separation.md)).
- An agent's keys stay in its own tabs: a key the page doesn't handle is dropped, never passed on to the window you
  are typing in ([D-31](../decisions/0031-agent-keyboard-isolation.md)).
- The browser's own pages (`purowser://` history, bookmarks, settings, passwords and the others) are yours alone.
  Agents can't open, read or act on them, and a web page can't go to them, frame them or ask them anything
  ([D-59](../decisions/0059-the-browsers-own-pages.md)).
- A page in an agent's tab that asks for full screen doesn't take your display
  ([D-55](../decisions/0055-full-screen-nobody-sees.md)).

## Sign-ins and secrets
- Agents never see a saved password. An agent asks the browser to type one, only on a page of that sign-in's site and
  only if you allowed it; the journal records the action without the password
  ([D-41](../decisions/0041-signing-agents-in.md), [guide](credentials.md)).
- Saved passwords are sealed (AES-256-GCM) with a key kept in your macOS Keychain: the profile's files never hold them
  in plain text.
- Secrets in the traffic an agent reads (cookies, saved passwords) come as placeholders. The browser puts the real
  value back only in the same place of a request to the same site, sent through the browser
  ([D-39](../decisions/0039-secrets-in-traffic-an-agent-sees.md)).
- Payment card and one-time code fields are refused to agents unless you set that setting to allow; the agent hands
  them to you to fill ([guide](approvals.md)).
- What you type into such a field is not shown back to an agent: not in what it reads of the page, not in its
  picture of it (drawn as dots), and a card number not in the request that carries it either (masked, like a typed
  password, by its digits alone, so also where the field is in a payment provider's frame).
- Purowser never solves a CAPTCHA or a one-time code check for an agent: it hands the page to a challenge handler,
  which can ask you to do it in the agent's tab ([guide](challenges.md)).

## What agents may do on a site
- Each site has a policy you set: allow, ask, read only or block. Every agent call passes one check where the browser
  dispatches it; scripts, workflows, network requests and Paw included
  ([D-49](../decisions/0049-what-agents-may-do-on-a-site.md)).
- A click or key that would send, post, buy or delete is held until the agent has seen what would go and confirms
  it ([D-48](../decisions/0048-a-send-is-shown-before-it-goes.md)). With the `sends` setting on ask, you see what goes
  and where, and say yes, before it goes ([D-50](../decisions/0050-the-user-sees-what-an-agent-sends.md)).
- The hold is asked where a press is made, whatever call makes it, and of requests an agent sends itself: a request
  that isn't a read is shown first too. A page's own "are you sure?" is yours to answer yes to; a site's camera,
  microphone or notification permission is never an agent's to give
  ([D-60](../decisions/0060-the-hold-is-asked-where-a-press-is-made.md)).
- What an agent asks of you (a copy of your tab, a sign-in, network contents, the site data) is a setting: ask, allow
  or refuse. Agents can't change these settings
  ([D-42](../decisions/0042-agent-approvals-are-the-users-settings.md), [guide](approvals.md)).
- A file from outside an agent's own folder goes to a site only after you see the agent, the site and the file
  (unless the `sends` setting allows it) ([D-53](../decisions/0053-files-sent-to-sites.md)).

## What agents share
- The tabs of one profile share its web session: a site sees the same signed-in account in an agent's tab as in yours.
  Tab ownership decides which tabs an agent drives; it doesn't keep cookies apart. Use another profile for accounts
  or agents that must be kept apart ([D-52](../decisions/0052-shared-web-session.md)).
- An agent reads its own journal and events only, and the traffic of its own tabs (and of a tab of yours while it is
  lent to it).
- Taking the profile's site data elsewhere (`session.export`) asks you first (unless you set that question to allow),
  and the data goes out encrypted
  (AES-256-GCM) ([D-17](../decisions/0017-export-blob-encryption.md)).

## When nobody can answer
A browser nobody watches (headless, or started without dialogs) has no one to ask, so each question that would be
asked has a fixed answer there: a copy of your tab or work in it is refused, a saved sign-in needs a grant given
beforehand (`pw credential-grant`), HTTPS decryption and network contents are on, the session's own sign-ins and site
data aren't asked about (they are its agents'), and a file from outside an agent's folder isn't sent
([D-42](../decisions/0042-agent-approvals-are-the-users-settings.md)).

## Code an agent runs
- A script (`script.run`) runs in a worker process of its own, in a macOS sandbox that denies by default. It reaches
  the browser only through protocol messages, so every call it makes passes the same checks
  ([D-19](../decisions/0019-script-isolation.md), [guide](scripting.md)).
- What the browser runs in a page for an agent runs apart from the page's own scripts, out of their reach. Observe
  mode, off by default, is the exception: its hooks sit in the page's own world, where the page can notice them
  ([D-13](../decisions/0013-js-isolation.md)).

## The app
- It sends no usage data. A test runs it on local pages and checks that neither the app nor its web processes reach
  anything but loopback.
- An update installs only when it is signed with the update key and its code signature matches the installed copy's,
  and only after you agree ([D-58](../decisions/0058-updates.md)).

## What it can't protect against
A program that runs as your macOS user without a sandbox can read the profile's files directly (history, the journal,
the engine's cookie store) and can connect to the control socket as any agent can. Run agents you don't trust in a
sandbox that keeps them out of `~/Library` and away from the socket.

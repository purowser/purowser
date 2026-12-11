# D-49: What agents may do on a site is the user's

- Status: Decided

## Context
The user's approvals (D-42) are by kind of request: decryption, sign-ins, site data. Nothing let the user say what
agents may do on a given site: never touch the bank, only read the news, ask before anything on a shop. Left to an
agent's instructions, such a rule holds only as long as the agent follows them, and a page can try to talk it out of
them.

## Decision
**Each site has an agent policy, set by the user and enforced by the browser at one place every agent call passes
through.**

- **Four answers.**

  | Policy | Agents on that site |
  |---|---|
  | `allow` | as today (the default) |
  | `ask` | open and read freely; every action that changes something on the page waits for the user's yes in the bar |
  | `read-only` | open and read; no action, no script in the page, no request other than a plain read (`GET`/`HEAD`) |
  | `block` | can't open it, and a tab that arrives there (a link, a redirect) is stopped |

- **One check, every way in.** Every method of the agents' protocol is classed as `open`, `read`, `act` or `send`;
  the class decides what each policy lets through. The check runs where the browser dispatches agent calls, so
  scripts, workflows, network requests and the built-in assistant pass through it as plain calls do. A method with
  no class is a build failure (a test walks the protocol's list).
- **Which site counts.** For what happens in a page, the tab's site, and for an action inside a frame of another
  site (D-46) the stricter of the two. For a request an agent sends (`net.*`), the stricter of the tab's site and
  the address it goes to. For an address an agent opens or navigates to, that address's site.
- **Blocked before anything leaves.** Opening, navigating and every redirect of an agent's tab (a server's
  included) are decided before the request goes: a blocked site never sees the agent's tab, not even a cookie. An
  action held for an `ask` site is refused if its page left that site before the yes.
- **What `read-only` lets through:** opening and navigating, reading, looking (view, read, screenshot, extract),
  scrolling, pointing (hover), waiting, closing its own tabs, answering a page's dialog with "cancel", and a click on
  a link that only goes to an address. Not: typing, picking, ticking, pressing keys, other clicks, uploads, scripts
  run in the page, and requests other than `GET`/`HEAD`.
- **Not through an agent call, and still covered.** The assistant reading the user's own tab follows the tab's
  site's policy (`block`: it isn't read). A workflow's steps run as a script's calls, each checked.
- **What the user answers each time stays theirs.** A copy of the user's tab, work in it, and the site data as a
  whole are put to the user every time (D-42), who sees what is asked; the policy doesn't answer for them.
- **Stronger than the other switches.** The policy is checked before the approvals (D-42), the send hold (D-48)
  and the assistant's YOLO: none of them lets an agent past it.
- **Matching** as sign-ins match (D-41): the site's registrable domain covers its subdomains; an address with no
  registrable domain (`localhost`, an IP address) is matched as written, with any port; internationalised names are
  compared in their ASCII form.
- **Who sets it**, as the approvals: the site panel in the browser (the lock before the address: "Agents on this
  site"), `pw site-policy <site> <allow|ask|read-only|block|default>` and `pw site-policies`, which write the
  profile's file directly, and the daemon's `--site-policy <site>=<policy>`, which a session's site panel shows as
  fixed. **No protocol method writes it.** A change from the site panel is in force at once; one made to the file elsewhere (`pw site-policy`) within a second.
- **The agent is told why.** A refusal is `forbidden` and names the site and its policy, so the agent stops trying
  instead of looking for another way. An action whose page was stopped before a blocked site answers so too.
- **With no one to ask** (headless, or no dialogs), `ask` refuses.

## Source and evidence
Scope: agents' calls, their tabs' navigations, the assistant's reading. IT-434.

## Consequences
- A site the user marks `block` or `read-only` stays so whatever a page says to the agent.
- `ask` costs the user one answer per action on that site; `allow` is unchanged.
- Each new protocol method must be classed before it builds.

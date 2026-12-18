# D-42: Agent approvals are the user's settings

- Status: Decided

## Context
Purowser puts some of an agent's requests to the user in the browser window: a copy of their tab, work in it, HTTPS
decryption, network contents, sign-ins, site data. Whether it asks was fixed in the code. Requirement: nothing may
be a fixed default. An agent changing its own saved sign-ins shouldn't need the user, unless the user asks for that.

## Decision
- **Every such question is a setting** with three answers:
  - `ask`: the question, as before;
  - `allow`: it goes ahead without a question, in the GUI and headless;
  - `refuse`: `forbidden` everywhere.

  | Setting | What the agent asks | Default |
  |---|---|---|
  | `tab-copy` | a copy of the tab the user is looking at | ask |
  | `tab-access` | to work in the user's tab for a while | ask |
  | `decrypt` | HTTPS decryption, the user's traffic included | ask |
  | `network-contents` | network contents of its own tabs | ask |
  | `sign-in` | to sign in with a shared sign-in or the user's (D-41) | ask |
  | `own-sign-ins` | to add or remove sign-ins in its own vault (D-41, as amended) | allow |
  | `shared-sign-ins` | to add or remove sign-ins in the agents' shared vault | ask |
  | `export-data` | the browser's site data (all cookies) as a blob | ask |
  | `import-data` | to bring site data into the browser | ask |
  | `card-and-code-fields` | to type into a payment card or one-time code field (`ask` refuses too, pointing to `ask_user_to_fill`) | refuse |

- **`ask` with no one to ask** (headless, or started without dialogs) does what it did before. Headless, the
  sign-in changes and the site data aren't asked (a headless session's are its agents'), decryption and network
  contents are turned on, `sign-in` needs `pw credential-grant`, and a tab copy or access is `forbidden`.
- **`sign-in`:** `allow` lets every agent use the shared vault and the user's shared passwords on every site; `refuse`
  overrides earlier grants. An agent's own sign-ins never need it.
- **Who sets them**, all writing or overriding the same settings:
  - the browser: Settings → When an agent asks (`purowser://settings`); Allow there only after the browser's own
    sheet;
  - `pw approval <name> <ask|allow|refuse|default>` and `pw approvals`, which write and read the profile's
    `agent-approvals.json` directly, never through the agents' protocol (as `pw credential-grant`);
  - the daemon: `purowserd --approval <name>=<answer>`, repeatable. It is passed to each session's host, where it
    overrides the file, and the browser's window shows it as fixed.
- **Agents never change them.** No protocol method writes them. The file is the user's, like the grants: a program
  running as the user can edit it (D-41's boundary).
- A value a setting doesn't know (a newer file, a typo) is refused when set, and read as the default.

## Source and evidence
Scope: the agent approvals. IT-340.

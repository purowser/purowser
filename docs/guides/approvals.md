# Agent approvals (D-42)

Some of what an agent asks for is the user's to give: a copy of their tab, work in it, HTTPS decryption, sign-ins, site data. Each kind has a setting that says what Purowser does:
- `ask`: puts the question in the browser window;
- `allow`: goes ahead without a question;
- `refuse`: answers `forbidden` at once.

Agents never change these settings: no protocol method writes them.

| Setting | What the agent asks | Default |
|---|---|---|
| `tab-copy` | a copy of the tab you're looking at (`page.fork_request`, MCP `request_tab`) | ask |
| `tab-access` | to work in your tab for a while (`page.access_request`, MCP `request_access`) | ask |
| `decrypt` | HTTPS decryption, your traffic included (`net.config` `decrypt`) | ask |
| `network-contents` | network contents of its own tabs (`net.config` `contents`) | ask |
| `sign-in` | to sign in with a shared sign-in or yours ([credentials](credentials.md)) | ask |
| `own-sign-ins` | to save or remove sign-ins in its own vault | allow |
| `shared-sign-ins` | to save or remove sign-ins in the agents' shared vault | ask |
| `export-data` | your site data (all cookies) as a blob (`session.export`) | ask |
| `import-data` | to bring site data into the browser (`session.import`) | ask |
| `card-and-code-fields` | to type into a payment card field (number, expiry, security code) or a one-time code field; `ask` refuses too and points the agent to `ask_user_to_fill` | refuse |

## Setting them
- **In the browser:** Settings → Agents → **Agent Approvals…**: a popup per kind (Ask Me, Allow, Refuse).
- **From the shell:**
  ```sh
  pw approvals                             # each kind, its answer, and whether you set it
  pw approval export-data refuse
  pw approval own-sign-ins ask
  pw approval export-data default          # back to the default
  pw --profile <dir> approval decrypt allow  # another profile (a daemon session's directory)
  ```
  `pw approval` writes the profile's `agent-approvals.json` directly, never through the agents' protocol. The browser picks the change up at once.
- **For a daemon's sessions:** `purowserd --approval export-data=refuse --approval tab-copy=refuse`. Each session's host gets the flags, and they win over the session's file. A window shows such a setting as fixed.

## What `ask` does when no one can be asked
In a headless session, or a browser started for automation without dialogs, `ask` keeps Purowser's earlier behaviour:
- saving and removing sign-ins and the site data need no question: a headless session's are its agents';
- decryption and network contents are turned on;
- `sign-in` needs a grant (`pw credential-grant <agent> <site>`);
- a tab copy or access is `forbidden`.

`allow` and `refuse` mean the same everywhere.

## Notes
- `sign-in`: `allow` lets every agent use the shared vault and your shared passwords on every site, with no grant. `refuse` overrides earlier grants. An agent's own sign-ins never need it.
- A setting refused answers `forbidden`, with a message that names the setting.
- The file belongs to the user, as the credential grants do. A program running as you can edit it; agents that only use Purowser's protocol can't.

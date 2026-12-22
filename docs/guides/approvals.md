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
| `sends` | to let a send go that the agent checked and confirmed: a post, a message, an order, a deletion (D-48); `ask` shows you in the bar what goes and where first ([below](#before-an-agent-sends-d-50)) | ask |

## Setting them
- **In the browser:** Settings (`purowser://settings`) → **When an agent asks**: a menu per kind (Ask Me, Allow,
  Refuse). Setting one to Allow asks you first, in a sheet on the window.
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
- a tab copy or access is `forbidden`;
- `sends` is `forbidden`: an unattended agent never sends unless you let that session send ([below](#letting-unattended-sessions-send)).

`allow` and `refuse` mean the same everywhere.

## Notes
- `sign-in`: `allow` lets every agent use the shared vault and your shared passwords on every site, with no grant. `refuse` overrides earlier grants. An agent's own sign-ins never need it.
- A setting refused answers `forbidden`, with a message that names the setting.
- The file belongs to the user, as the credential grants do. A program running as you can edit it; agents that only use Purowser's protocol can't.

## Before an agent sends (D-50)
A click on a button that sends, posts, buys or deletes, or Enter in a form that has one, is held until the agent
confirms it with the key the hold gave (D-48). With `sends` on `ask`, the confirmed send then waits for you: the bar
says which agent, which site and which button, and what the form holds, field by field. Line breaks and direction
marks in the text show as ⏎, ⟨RTL⟩ and ⟨LTR⟩, so the text can't pass itself off as another line. A send that isn't in
a form (a message box with its own Post button) says that what goes can't be shown there. **Send** lets it go;
**Deny** refuses it, and the agent is told nothing was sent. When the bar has to cut what the form holds, **Show all**
shows every field in full, its marks still visible. **Always for this site** lets this send go and agents' later sends
on that site (that site only, not its subdomains) go without asking you; the site panel says so under "Agents on this site", and its **Ask again** takes it
back (`pw site-policy <site> sends-ask` does the same; `sends-go` sets it).

The same question is asked of every way an agent can send, each in its own words
([D-60](../decisions/0060-the-hold-is-asked-where-a-press-is-made.md)):
- a press or a key on anything that sends, whatever names it (a row's menu item, a link that acts, Space on a
  button, a choice that submits its form as it is made);
- a request the agent sends itself (`net.fetch`, `net.send`, `net.replay`, or a page's request it changed on its
  way) that isn't a read: the bar shows its method, its address and its body;
- a page loaded again that was reached by posting a form: loading it sends the form again (**Allow** / **Deny**);
- a yes to the page's own "are you sure?": the bar shows the page's question (**Allow** / **Deny**). A site's
  permission question (camera, microphone, notifications) is never an agent's to answer with yes;
- a learned workflow's request step that isn't a read, each time the workflow runs.

What **Send** lets go is the form as you saw it. If the page changes it as the button is pressed (its text, a hidden
field, or where it goes), the press is stopped and nothing goes; the agent gets
`not_actionable` (reason `changed_at_press`), naming the field that changed but never its value. A page that changes
the form and then sends by script, after the press went by, isn't caught this way (see D-50).

A send in a frame of another site (a payment form, say) counts that site's agent policy (below) as well as the page's,
and the question names the frame's site. A learned workflow's send step asks the same way when the workflow runs with
`allow_side_effects`; a **Deny** stops the run there.

On a site whose agent policy is `ask` (below), a send asks once, here, whatever `sends` says; the click that sends
isn't asked about separately. The built-in assistant asks in its own panel instead (or not, in YOLO).

### Letting unattended sessions send
With no one to answer, `ask` refuses, and the agent gets:

```
forbidden: held sends go only with the user's yes, and no one can answer here (the browser is headless or has no
dialogs). Don't retry: the user lets unattended sessions send with `purowserd --approval sends=allow`,
`pw approval sends allow`, or Settings → When an agent asks; tell them
```

To let them send without a question, say so where the agents can't:
- **Every session a daemon starts:** `purowserd --approval sends=allow`.
- **A profile** (your own browser, which an MCP server or `pw` without `--profile` drives, or a profile you give):
  `pw approval sends allow`, or `pw --profile <dir> approval sends allow`. It writes the profile's file, so it works
  with the browser closed too, before an MCP server starts it.
- **In the browser:** Settings → When an agent asks → *Sending, posting, buying or deleting* → Allow (and Allow
  again in the sheet that asks).

`allow` keeps D-48's hold: the agent still confirms what goes with the hold's key. `refuse` refuses every send.

## What agents may do on each site (D-49)
Besides the kinds above, each site can have an agent policy. It covers the site and its subdomains (`example.com`
covers `mail.example.com`; a more specific site set wins), for every agent and every way an agent acts: its calls,
its scripts, its workflows' steps, and the built-in assistant.

| Policy | Agents on that site |
|---|---|
| `allow` | as without a policy (every site with none) |
| `ask` | open and read freely; each action that changes something (a click, typing, a pick, a key, an upload, a request that isn't a plain read) waits for your yes in the bar; with no one to ask, refused |
| `read-only` | open, read, look, scroll, wait, cancel a dialog; nothing that changes the page, and no request other than `GET`/`HEAD` |
| `block` | never opened: an open, a link, a redirect or a frame of an agent's tab is stopped before its request, so the site doesn't see the tab; the assistant doesn't read it either |

An agent refused by a policy gets `forbidden` with the site and the policy named, and is told not to look for another
way. A click whose page was stopped before a blocked site answers the same way.

- **In the browser:** the lock before the address → **Agents on this site**.
- **From the shell:**
  ```sh
  pw site-policies                         # every site with a policy
  pw site-policy bank.example block
  pw site-policy news.example read-only
  pw site-policy shop.example ask
  pw site-policy shop.example default      # back to allow
  ```
  A site is given by its host or an address (`https://www.shop.example/cart` is `shop.example`), in its ASCII form
  (`xn--…` for a name with other letters). The browser picks a change up within a second.
- **For a daemon's sessions:** `purowserd --site-policy bank.example=block --site-policy news.example=read-only`. The
  flags win over each session's file, and the site panel shows them as fixed.

A site's policy comes before the approvals above, the hold on sends (D-48) and the assistant's YOLO: none of them
lets an agent past it.

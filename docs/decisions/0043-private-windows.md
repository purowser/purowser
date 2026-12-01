# D-43: Private windows

- Status: Decided

## Context
The user wants a window whose pages leave nothing behind on the Mac when it closes. Purowser keeps a lot per profile:
history, the session to restore, the origins that have site data, site icons, site permission decisions, a closed-tab
list, a diagnostic log, the network proxy's records, and WebKit's own site data. Agents and the assistant read pages
and send what they read elsewhere.

## Decision
- **File → New Private Window** (⇧⌘N) opens a window marked private (its frame and a label say so). Its tabs, and
  every page made from them (a popup, a link opened in a new tab or window, a tab dragged out, a reload after a
  crash, a wake from sleep), are private. A private tab can't be moved into a normal window, nor a normal one into a
  private window.
- **One data store, in memory**, for all private windows of a launch: cookies, storage and caches live in it and are
  gone when the last private window closes (a new private window after that starts empty). Nothing comes in from the
  profile's store.
- **Nothing written for its pages**: no history (it isn't recorded; the address field may still suggest from the
  normal history), no session restore, no origins list, no site icons on disk (none fetched through the app's shared
  URL session either), no remembered site permissions (each is asked; the answer holds for the window's life only,
  and the profile's decisions don't apply), no closed-tab entries once the window is gone, no downloads list entries
  once it closes (a downloaded file is the user's and stays in Downloads), no address or title of its pages in the
  diagnostic log.
- **Off the network proxy**: private pages don't go through the profile's proxy, so their traffic is neither
  recorded nor decrypted.
- **No agents, no assistant**: agents never see or get private tabs (no copy, no access, no listing); the assistant's
  panel doesn't open in a private window (what it reads goes to a model provider).
- **Passwords**: saved sign-ins fill as in a normal window; Purowser doesn't offer to save new ones there.
- **Window restoration**: macOS doesn't keep a private window's state or picture.

## Checked by
A canary sweep: a unique word in a private page's address, title, a cookie and a downloaded file's name, visited and
then the browser quit (and, separately, killed); the profile and Purowser's folders under `~/Library` are searched
for it and it is nowhere. The same steps in a normal window leave it where expected, so the sweep can find it.

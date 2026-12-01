# D-43: Private windows

- Status: Decided

## Context
The user wants a window whose pages leave nothing behind on the Mac when it closes. Purowser keeps a lot per profile:
history, the session to restore, the origins that have site data, site icons, site permission decisions, a closed-tab
list, a diagnostic log, the network proxy's records, and WebKit's own site data. Agents and the assistant read pages
and send what they read elsewhere.

## Decision
- **File → New Private Window** (⇧⌘N) opens a window that looks private and always the same: dark chrome on one
  fixed frame color whatever the theme, tint or translucency chosen (its pages keep the user's light or dark), a
  private window's mark (an icon) in the toolbar, a title ending in "(Private)" (the Window menu, the Dock, Mission
  Control), and a new tab that says what is and isn't kept instead of the greeting page and
  its sites from the history.
- **Only the browsing**: no notes, bookmarks or assistant there. Their buttons and the bookmarks bar aren't shown,
  and their menu commands and shortcuts do nothing in it. Its tabs, and
  every page made from them (a popup, a link opened in a new tab or window, a tab dragged out, a reload after a
  crash, a wake from sleep), are private. A private tab can't be moved into a normal window, nor a normal one into a
  private window.
- **One data store, in memory**, for all private windows of a launch: cookies, storage and caches live in it and are
  gone when the last private window closes (a new private window after that starts empty). Nothing comes in from the
  profile's store.
- **Suggestions while typing**: its address field completes searches as a normal window's does (what is typed goes
  to the search provider, as a search would), but shows nothing from the history.
- **Nothing written for its pages**: no history, no session restore, no origins list, no site icons on disk (none fetched through the app's shared
  URL session either), no remembered site permissions (each is asked; the answer holds for the window's life only,
  and the profile's decisions don't apply; notifications are refused, since they outlive the window), no closed-tab
  entries once the window is gone, no address or title of its pages in the diagnostic log or the loop reports. The
  downloads list keeps its downloads only until the last private window closes (one still running stays until it
  ends); a downloaded file is the user's and stays in Downloads.
- **Off the network proxy**: private pages don't go through the profile's proxy, so their traffic is neither
  recorded nor decrypted.
- **No agents, no assistant**: agents never see or get private tabs (no copy, no access, no listing); the assistant's
  panel doesn't open in a private window (what it reads goes to a model provider).
- **Passwords**: nothing of the profile's comes in by default, saved passwords included: they don't fill there, and
  Purowser never offers to save one there. Settings → Passwords → "Fill saved passwords in private windows" lets
  them fill (pages opened after the change).
- **Window restoration**: macOS doesn't keep a private window's state or picture.

## Checked by
A canary sweep: a unique word in a private page's address, title, cookie and storage; the browser quits; the whole
profile, and every file written during the test in Purowser's folders under `~/Library` (WebKit, caches, HTTP
storage, saved window state), are searched for it and it is nowhere. The same steps in a normal window leave their
word in the history, so the sweep can find what is there. The same run checks that private cookies don't reach a
normal window, that a new private window after the last one closed starts empty, that agents neither list private
tabs nor open pages there, that the assistant, notes and bookmarks controls aren't shown and the mark is, that its
pages follow a light theme while its chrome is dark, and that saved passwords fill only with the setting on.

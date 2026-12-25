# D-59: The browser's own pages

- Status: Decided (built: `purowser://history`, `purowser://workflows`, `purowser://bookmarks`,
  `purowser://settings`, `purowser://passwords`, `purowser://about`, `purowser://usage`, `purowser://play`,
  `purowser://journal`)

## Context
History lived in a window of its own: it had no way to remove one page or a span of time, and it stayed on the
screen after the last browser window closed. A page in a tab is where people look for their history, and the same
shape suits the other lists the browser keeps (workflows next). But a page that shows the user's whole history and
can remove it is the most private thing a tab can hold: a web page in the next tab, a site's redirect, a popup or an
agent must never reach it.

## Decision
**The browser's own pages are served at `purowser://` in the user's tabs, and guarded from the browser's own state,
never from what a page says.**

- Every normal tab's configuration knows the scheme (a tab can only show what it knew from the start), but a tab goes
  to one of these pages only when the browser sends it there (the address field, History → Show All History, a tab
  restored, reopened, woken or duplicated) or by going back, forward or reloading; the pass is for the tab's very next
  navigation. A link (in the tab or a new one), `location`, a redirect, a frame or a popup of a web page is stopped
  before it starts.
- The page's requests (its files, the list, a removal) are answered only to a user's tab whose main frame shows that
  page, for that document's own requests; reading the list or changing it only as a POST carrying a key the page was
  served with (a web page can't read the page, so it can't know it). A web page's fetch, form or image gets nothing,
  even in the moment its tab is already on its way back to the page.
- Agents never open, read or act on them: opening one, or going back or forward to one, is refused, and a user's tab
  an agent was let work in is closed to the agent while it shows one. A request for a copy of the user's tab, or for
  access to it, gives nothing while one of them is in front, even when the user allows it (the agent is told why).
  The assistant doesn't read them either (for now).
- Titles and addresses on the page come from web pages: they are set as text only, under a content policy that lets
  in nothing but the page's own files (no remote icons: an icon request would tell a site the user opened their
  history). The page's own visits aren't history.
- The game (`purowser://play`) is a page like the others: drawn by its own script, with no picture file and no
  request but its own; the profile keeps only its best score and its look. A user's tab that can't reach a web
  address for want of a connection (the engine says so, or the load failed while the Mac is on no network at all:
  its interfaces are asked, nothing is sent) shows the game in that page's place, as an error page is shown: the
  tab stays at the address (Reload and Back try it again; no visit is recorded), the game's document is the
  browser's (WebKit's own way to show a page in place of one that failed; where it is missing, the error screen as
  before). The browser marks the web view as it does this; only the commit that follows keeps the mark, and while
  it holds, every guard counts the tab as showing the browser's page. Not for a site that refused, never in an
  agent's tab or a private window's. The game says what the system said and where; it opens the address again in
  that place when the connection comes back before a run started, or when asked.
- A private window's tabs never show them (it keeps nothing, D-43): History, or the address typed there, opens in the
  front normal window, in the tab that already shows it if there is one.

## Consequences
- History: search, the latest first by day, a page removed with its trash button (or Delete), or the last hour, the
  last 24 hours, the last 7 days or everything cleared. A range removes the pages last visited in it, older visits of those pages
  included (history keeps one entry per address).
- A web page's link to `purowser://history` does nothing; typing it in the address field opens it.
- The pages are one table (name, files, strings, what its document may ask): the handler and the guards read it, a
  page's document can't ask another page's routes, and each new page comes behind the same guards. They share one
  shell (style and helpers), so they look and behave as one thing.
- Usage is a page (Purowser → Usage): what all of Purowser uses (memory, CPU and disk activity of each of its
  processes, read once a second while the page is in front) and the space its files take.
- About Purowser is a page too: the version and the commit it was built from, the engine, Safari, the system, the
  chip, whether the build updates itself (Check now), the profile's folder (Show in Finder), the licences.
- Workflows is a page: those for the site of the tab the user came from first; inputs, Run, and what the run says
  (a result, a question, a stop). The browser keeps each run, so a reload finds it again; the page asks for its
  state until it settles. A step that changes something outside the page goes on only after the browser's own
  confirmation (a sheet on the window): the page's Allow alone lets nothing go.
- Bookmarks is a page (Bookmarks → Edit Bookmarks…, and the bookmarks bar's menu): the bar's order; a bookmark
  moved by dragging its grip or with ⌥↑ / ⌥↓, its name and address changed in place (words that aren't an address
  change nothing, and the page says so), removed with its trash (Undo puts it back where it was). A change made
  elsewhere (the star, the bar's menu) shows on the open page at once. The bar's own Edit… keeps its sheet.
- Settings is a page: appearance, tabs, language, passwords, what happens when an agent asks (D-42), experiments.
  A change applies at once, except one that widens what agents may do (sharing saved passwords with them, an
  approval set to Allow): the page's request only asks, the browser puts its own sheet on the window, and the
  setting changes only with the user's yes there. A setting the daemon fixed for the session can't change.
- Passwords is a page: sites and usernames, never a password in the list. Show and Copy first ask the system to
  prove it is the user; that unlocks the document that asked (the key it was served with) for two minutes, so a
  reload or another tab starts locked. A shown password is handed to that document once, and the page lets it go
  when the unlock ends, when the tab is hidden or left; Copy never gives the page the password (the browser puts it
  on the clipboard). Delete and Import are the browser's sheets.
- None of these pages can be inspected, viewed as source, saved or printed (View → View Source, Developer → Show
  Web Inspector, F12, Save Page As… and Print… do nothing on them), and a right click opens no menu, but Cut, Copy
  and Paste in a field being typed in: what they show is the user's own.
- The address field suggests the browser's pages while `purowser:` is typed.

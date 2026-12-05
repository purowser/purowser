# D-44: What a page can tell about who acts in it

- Status: Decided (the default pace, and what remains from script, are open)

## Context
A site looks at whoever uses it: by script (the window, the focus, every event of a click or a key) and on its
server (how the connection is opened, which headers come and in what order). A page an agent acts in must show it
what a page a person acts in shows. The measure is Safari on the same Mac, since Purowser's pages run in the same
engine and say so in their user agent: whatever separates one of our pages from Safari's separates it from every
person who browses on a Mac.

D-13 keeps our own scripts out of the page's world, and D-12 makes input native. Both held, and neither was
enough. Measured against Safari, a page in Purowser could still tell, in every tab, that it was not in Safari, and
in an agent's tab that no person was there:

- its window had no frame (`outerWidth` 0), and events' screen points lay outside the window the page read;
- the user agent named a Safari version that this Mac doesn't have;
- interfaces Safari shows to every page were missing (Apple Pay and Payment Request, Push, Digital Credentials,
  the media session coordinator);
- the HTTP/2 preface and the order of request headers were another client's than Safari's, on every request;
- an agent's page never had the keyboard (`document.hasFocus()` false while it was typed into), its pointer never
  moved (no `mousemove`, CSS `:hover` never applied), a press reported no button down and lasted a millisecond, keys
  came eight milliseconds apart with no time between down and up, the wheel never turned, and hover, lists,
  scrolling and dragging were events from script (`isTrusted` false).

## Decision
**A page gets from an agent what it gets from a person, by the engine's own means, and nothing of it reaches the
user's screen, keyboard or pointer.**

- **The window.** WebKit's question about the page's window frame is answered: the real frame of the window the
  page is in. A parked page (an agent's, on its stage) gets the frame its own window would have around where the
  page is, so the frame and the screen points of its events agree, as they do in a window a person uses.
- **Safari's version** in the user agent is the installed Safari's.
- **Safari's interfaces** are switched on with WebKit's own feature switches. A sheet a page opens over an agent's
  parked page (a payment sheet) is never shown: the page is told it was dismissed.
- **Safari's HTTP loader.** WebKit gives the system's newer loader to Safari by name, and to another app that asks
  with a default. We ask exactly when Safari gets it (the system's own switch says), so the preface and the header
  order are Safari's where Safari's are the newer loader's, and the older one's where Safari keeps that.
- **The keyboard.** Each parked page has a stage window of its own, where it holds the keyboard; and the page is
  told (by WebKit's entry for a view about to move to another window) that its window is one that answers "I am the
  front window". So every agent's page is focused and active at once, each as in a window of its own. The stage
  itself never claims to be the front window: for a password field focused in a front window WebKit turns on the
  system's secure keyboard entry, which would stay on, for every app, while an agent's sign-in page sat in the
  background. Asked of the real window, that never happens.
- **The browser's own requests** (`net.send`, a replay, a workflow's data step; `own_client.rs`) go out through
  the system's HTTP client set up as the engine's is: the same TLS hello and HTTP/2 preface as a page's request.
  A request that says nothing of how it is made leaves as an address typed into the browser does, header for header
  (the same names, values and order as Safari's navigation); the user agent is the pages'. A request shaped as a
  page's own keeps its headers; the loader writes `Priority` from the urgency it names. The app's transport
  security setting allows arbitrary loads for the whole app (a browser loads what it is given), which is also what
  gives this client the hello the pages have.
- **The pointer** (`pointer.rs`). Each page has one. It travels to a target on a slightly bowed path of moves, the
  page sees it come, and `:hover` applies. A press holds its button for a moment and reports it down; a key rests
  down for a moment, with its modifier keys going down before and coming up after (a capital letter is Shift, the
  letter, Shift); a scroll by a distance is a run
  of wheel steps over the page or over the list it is meant for. `act.hover`, `act.scroll` and `act.drag` (a
  slider, a sortable list) are native; `act.select` is, where one key picks the option, as at a closed list.
- **Pace.** `PUROWSER_PACE`: `quick` (the default: every part of an action is there and takes a time a practised
  hand takes, at its short end), `person` (a person's measured pace), `instant` (nothing waits; for runs that
  measure the browser and for sites that are one's own).
- **Honest results.** Where an action still falls back to script, its result says `trusted: false`.

## What remains from script, or differs
- An HTML5 drag of a draggable element, a link, an image or selected text (`trusted: false`): the system's drag
  session follows the user's real pointer.
- `act.select` where one key doesn't pick the option (another option with the same first letter comes first), and
  lists that aren't closed pop-up lists.
- A scroll the wheel can't take all the way, and bringing a target into view before an action (a scroll with no
  wheel, as from the keyboard).
- `window.safari` and `window.browser` (Safari's own objects), and the platform authenticator, which needs the
  passkeys entitlement.
- Decryption mode: the proxy opens the connection to the server itself, with another TLS hello and HTTP/2
  preface than the engine's. Where that matters, the engine's own capture (D-40) shows a page's traffic without it.
- A replayed request sets its headers in the order they were captured in; the loader's table may still send two
  names the other way round than the page's request did. Its response headers come as the system keeps them: one
  value per name (cookies taken apart again), names in lower case, no order.
- Observe mode and the loop guard change the page's world by design. Both keep the engine's own functions to look
  at (name, length, prototype, source); a frame's own `Function.prototype.toString` asked about the top window's
  functions still tells.
- A page a user watches while another app is in front takes no pointer moves; `act.hover` there says
  `trusted: false`.

## Consequences
- An action takes longer than back-to-back events did: a click by the pointer's way and its hold (tens of
  milliseconds), typing by its keys' rhythm. `instant` is there where that matters more.
- Private WebKit entries are used (the window-frame question, the simulated pointer move, move preparation, the
  feature switches, the loader default, the session's loader choice); each is checked to exist, and without it the
  page is as it was before.
- Tests that resolve made-up hosts or trust a test root keep the proxy's own client for the browser's requests
  (the system's client knows neither); the system's client is checked by hand against real hosts.
- IT-390 (`it390_a_page_sees_a_person`) holds the behaviour: it fails when a page can again tell a program from a
  person by any of the above.

## Source and evidence
Measured on macOS 26.1 with Safari 26.1 as the reference, each fix alone and then in the product, in every mode a
tab can be in.

# D-44: What a page can tell about who acts in it

- Status: Decided (what remains from script is open)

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
- **Safari's interfaces** (Digital Credentials, the media session coordinator) are switched on with WebKit's own
  feature switches. Not Apple Pay or Push: see below.
- **`window.browser`**, Safari's object for a page to message an extension: WebKit provides it itself once the
  configuration has an extension controller (macOS 15.4 and later). Ours has no extension and keeps nothing on
  disk.
- **Safari's HTTP loader.** WebKit gives the system's newer loader to Safari by name, and to another app that asks
  with a default. We ask exactly when Safari gets it (the system's own switch says), so the preface and the header
  order are Safari's where Safari's are the newer loader's, and the older one's where Safari keeps that.
- **The keyboard.** Each parked page has a stage window of its own, where it can hold the keyboard; and the page is
  told (by WebKit's entry for a view about to move to another window) that its window is one that answers "I am the
  front window". So every agent's page is active at once, each as in a window of its own. A page an agent opens is
  as one opened by an address typed into Safari: without the keyboard at its first script (`document.hasFocus()`
  false), then its window's `focus` a moment (0.12 to 0.4 s) after its document is parsed or its load has finished,
  whichever comes first (a page whose load never ends gets it too), with no click (measured in Safari: 0.1 to 1.1 s
  after the page started, no press near it), or at the agent's first press or key if that comes sooner. An address
  given to a page that has the keyboard (`page.navigate`) is as one typed into the field: the new document starts
  without it. A page that follows a link keeps the keyboard, and a tab or window a page opens has it from its start,
  as in Safari. The stage
  itself never claims to be the front window: for a password field focused in a front window WebKit turns on the
  system's secure keyboard entry, which would stay on, for every app, while an agent's sign-in page sat in the
  background. Asked of the real window, that never happens.
- **The browser's own requests** (`net.send`, a replay, a workflow's data step; `own_client.rs`) go out through
  the system's HTTP client set up as the engine's is: the same TLS hello and HTTP/2 preface as a page's request.
  A request that says nothing of how it is made leaves as an address typed into the browser does, header for header
  (the same names, values and order as Safari's navigation); the user agent is the pages'. A request shaped as a
  page's own (a replay) keeps its headers, spelled as written (a captured request's names, which the proxy's own
  map keeps only in lower case), set in one order found to leave as the engine's own fetch, XHR, fetch post, fetch
  with credentials, form submission and navigation do. The captured `Accept-Language` is left to the loader, which
  writes the same in the engine's place (one set by hand lands elsewhere and moves others with it); one an agent
  sets goes as set. A bare request no longer gets the pages' value set by hand once a page has been read. A
  request's `Cookie` goes into a cookie store of its own for that one request, which the loader reads as it reads
  the engine's: the loader writes it after its own headers, where the engine's request has it (a `Cookie` set by
  hand lands among the others wherever it is set). The loader writes a site's cookies longest path first, then by
  name in byte order, the engine's as these: where a name in the value doesn't follow the one before, the path got
  shorter, and the cookies are given paths of the request's address that keep the order (a name twice included).
  Each such store serves one request at a time and is emptied
  after it, the answer's cookies with it; a value a store wouldn't give back byte for byte goes as given. The loader
  writes `Priority` from the urgency it names. The app's transport
  security setting allows arbitrary loads for the whole app (a browser loads what it is given), which is also what
  gives this client the hello the pages have.
- **The pointer** (`pointer.rs`). Each page has one. It travels to a target on a slightly bowed path of moves, the page
  sees it come, and `:hover` applies. It rests there a moment, then presses: a few pixels off the middle of its target,
  another point each time (the exact middle where the place of a press is its meaning: a slider, a picture, a canvas, a
  field that holds text), holding the button for a moment and reporting it down. Keys come at a typist's rhythm,
  measured against a person typing in Safari (`typing.rs`): every event of a text is planned before the first goes
  out. The gaps between keys have a floor and a long tail, and are longer at a word's start, around marks and digits
  and after a capital, with a pause now and then. Keys are held by kind (a capital longer, a space shorter). About
  one key in eight is still down as the next goes down, where a hand rolls (a letter into a space or into the next
  letter, at the shorter gaps), never from a space, a digit or a mark, two at most, and never into a field that takes
  a few characters, where a code's boxes move on as a key comes up. Shift goes down a moment before its key, after
  the last key came up, and mostly comes up while that key is still down, so the key comes up as its small letter,
  as from a keyboard; capitals in a row share one Shift. Option goes down on the other hand's side from its key and
  comes up after it; a chord's modifiers come up after its key. Each typed character is the key
  that types it on the Mac's own keyboard layout, with the Shift or Option it needs there (on a Turkish Q keyboard
  "i", "." and "@" are other keys than on a US one): a page reading `code` sees the keyboard a person here types on.
  A scroll by a
  distance is a run of wheel steps over the page or over the list it is meant for, shaped as two fingers on a
  trackpad make them: a pixel or two, a fast rise, a long coast down to a pixel a step, now and then a pixel
  sideways, and no step faster than a quick flick's (a long scroll takes more steps). `act.hover`, `act.scroll` and
  `act.drag` (a slider, a sortable list) are native. `act.select` picks from a pop-up list as a hand does: the
  pointer presses the list, and the menu the list asks for is answered by the browser instead of shown, after the
  moment a hand takes over a menu; it takes the button's release as a shown menu does, and the page gets the press,
  the list's focus, `input` and `change`, and no key (the next press then has no `pointerdown`, as in Safari after a
  menu). A menu an agent's page asks for any other way closes unchanged; the user's own lists show theirs as ever.
  A list shown open (`size` above one, or `multiple`) is picked by a click on the option's row, after the list has
  turned under the wheel to show it, as a person picks: the press on the option, the list's focus, the release,
  `input`, `change`, the click (measured in Safari).
  An HTML5 drag (a draggable element, a link, a picture, selected text) is a press, a hold, the way to the drop with
  the button held, and a release; the drag the page then starts is run by the browser instead of the system (whose
  drag follows the user's real pointer): its moves are the agent's pointer, its release the drop, and the page gets
  a person's drag events (about 200 `dragover` a second, as in Safari) and no `mouseup` while it lasts; once the page has taken the drop, the release reaches
  it where it was let go (`pointerup`, `mouseup`, no click), as Safari often hands it on. Its data leaves the
  system's shared drag pasteboard at once for one of its own, and it never starts while the user's button is down.
- **A target that shows only under the pointer.** A message's own buttons, shown only while the message is under
  the pointer, can sit apart from it; when the pointer's way left the message and the buttons went, the pointer goes
  back and comes again over the message, crossing the gap in one step, as a hand that knows the way does.
- **The press goes to its target, or nowhere.** Between the look that placed a target and the pointer's arrival a page
  can take it away, move it, draw it anew, or lay something over it: a cookie notice, a menu the way crossed, a card's
  own buttons. So there is a look right before the press: what the press would act on has to be the target, since that
  is what the rule for sending and deleting was asked about. What lies over it may be there only because the pointer
  is, so the pointer goes back to see. A notice stays: the target is looked for again, scrolled from under it, or
  refused as covered with the name of what covers it. A menu closes, and the second way is one step that crosses
  nothing. What comes each time leaves the press to a point of the target beside it. Where there is none it takes the
  press as it would a person's (a preview, a second link to the same page), unless it is a control of its own or the
  rule for sending and deleting would hold a click on it: then it is named in the refusal. A target drawn anew in its
  place is pressed; one that is gone, or elsewhere each time the pointer gets to it, isn't. A page that moved it may
  still be filling in above it, so the pointer waits for it to hold still (150 ms, within a second) before it goes
  again. A target given as a point is whatever is there, and at `instant` this look is left out (but in a frame of
  another site).
- **The click is watched as well.** A page also changes in the milliseconds between that look and the press: what a
  scroll brought into view fills in just as the pointer arrives. So the helper listens at the windows for the click it
  was told of. When the button goes down on anything but what the look saw, the page hears nothing of that press, and
  the pointer goes again. When the page moves the target from under the button while it is down, no click comes of it,
  and no other control hears the button come up. A link is then pressed again, since it acts on a click alone (unless
  the page's code took the button's going down for itself); for anything else the answer says that no click reached it
  (`moved_at_press`), since the page may have acted already. What comes over a target that stays where it is counts as
  the press's own doing, as a list that opens over its button is, and hears the rest of it. Not caught: a frame of
  another site that comes over the target in those milliseconds, whose presses the page doesn't hear, and a listener
  the page has at its own window, which hears of a press before it is kept back.
- **Into view.** A target that lies whole and uncovered in the viewport, and that the boxes it is in show, is acted
  on where it is (the page was scrolled to centre every target, seen or not). One out of sight comes in by the
  wheel, in steps, over what has to scroll: the page until the box the target is in shows, then that box, up and
  down or sideways; a frame of another site the same way, the page until the frame shows, then the frame's own
  document. A stroke of the fingers at a time; a target more than a few strokes away is scrolled to as with the
  keyboard, and a scroll by a distance goes as far as the page goes, three strokes at most. A target a box cuts is
  pressed in the part that shows.
- **Pace.** `quick` is the default: every part of an action is there and takes a time a practised hand takes, at
  its short end. `person` is a person's pace; `instant` waits for nothing (for runs that measure the
  browser and for sites that are one's own). The cost of the default is known and taken: a click that changes the
  page is about 140 ms slower than at `instant`, a typed character about 115 to 135 ms instead of 20. An agent asks for a pace of
  its own when it connects (`pace` in `hello`), for all its connections until the last one closes; the others keep
  the browser's (`PUROWSER_PACE`). The browser decides the timing because an agent names an element, not events.
- **No gesture is made up.** The browser's own calls into a page (to read it, to find an element, to see whether
  it is quiet) run without a user gesture. The system's public call makes one up each time, so a page nobody had
  touched counted as activated by its user (`navigator.userActivation`) and could do what only a gesture allows
  whenever it was read; in every tab, the user's too. A press or a key from an agent is a gesture, as a person's is.
- **Honest results.** Where an action still falls back to script, its result says `trusted: false`.

## What remains from script, or differs
- A single character pressed as a key (`act.press`, a shortcut) goes as its key on a US keyboard; typed text follows
  the Mac's layout.
- An HTML5 drag while the user holds their own button down (their drag is the system's), one a page starts only
  after the hand has let go, and one a page starts through the session entry (an attachment's, whose data is not
  on the drag pasteboard): ended with no drop, then from script. Compared with a person's drags in Safari: a link,
  a picture and selected text carry what Safari's do (a picture as a file, its address and its HTML); a drop sees
  copy and move allowed whatever the page's `effectAllowed`, as in Safari. After a drop Safari hands the release on
  to the page in some drags and not in others (2 of 6 measured); the browser always does, so a page's pointer is up
  again for its next press. A page that turns its drag down and drags by the pointer gets the hand's press, way
  and release, and nothing more.
- A pop-up list on a macOS without the menu entry used here is picked by one key where one key does it, else from
  script.
- A scroll the wheel can't take all the way; and bringing a target into view where the wheel isn't the way to it
  (a fixed box, a box with no place the wheel reaches, a target more than a few strokes away): a scroll with no
  wheel, as from the keyboard.
- **`window.safari`**, which sites ask for to tell Safari from a browser that only names it in its user agent (its
  `pushNotification` is a native object of Safari's own). Left out, by decision. Safari makes it with code of its own
  in the page's process. We built the same (a plug-in the pool names) and measured it: the object came out exactly as
  Safari's, but WebKit runs a page whose pool names an app's plug-in in another variant of its page process, one made
  for development: 8 entitlements instead of 175 (no hardened process, none of the sandbox's restrictions on the
  graphics and I/O paths), and in it an unseen page's `requestAnimationFrame` ran 5 times a second instead of 58 and
  pointer moves arrived 8 to a path instead of 20. A weaker sandbox for every page is no price for one object:
  rejected. Safari's own plug-in, named instead, loads in the normal process but makes no object without Safari at the
  other end. What remains is an object made by script in the page's world. Measured, it is the same as Safari's in ten
  rows of thirteen and passes every check in common use; a script that reads its functions' source, looks for a tag
  symbol on its prototype, or reads a `srcdoc` frame at once sees it was made. **Decided: not made.** Everything else a
  page reads here is true: the engine, its loader, its events. Without the object a page concludes "the system's engine
  in an app that isn't Safari", which is so, and is what other browsers built on it look like too. With a made one, the
  script that looks closely concludes "an object put there to pass for Safari", which is what tools that fake a browser
  do, and the one finding that makes a page doubt the rest. A missing object costs less than a false one, and D-13
  keeps our scripts out of the page's world. To look at again if a site is seen to turn a page away for this alone.
- The platform authenticator (`isUserVerifyingPlatformAuthenticatorAvailable()`), which needs the passkeys
  entitlement of a signed distribution. `window.browser` on macOS before 15.4.
- Decryption mode: the proxy opens the connection to the server itself, with another TLS hello and HTTP/2
  preface than the engine's. Reading a page's requests doesn't need it: the engine shows them (D-40, D-47), the
  ones a page makes after its load included. Holding, changing or mocking an HTTPS request still does.
- A replayed request leaves header for header as the engine's own request of its kind did, `Cookie` included
  (fetch, XHR, fetch post, fetch with an `Authorization` and a header of the page's own, form submission: measured
  over HTTP/1.1; a fetch to another site also over HTTP/2, where its header frame is the engine's and Safari's).
  The other kinds over HTTP/2 are not measured. A replay's response headers come as the system keeps them: one
  value per name (cookies taken apart again), names in lower case, no order.
- Observe mode and the loop guard change the page's world by design. Both keep the engine's own functions to look
  at (name, length, prototype, source); a frame's own `Function.prototype.toString` asked about the top window's
  functions still tells.
- **Apple Pay and Payment Request** are not offered to pages. They were switched on with the others, and a page
  then found them, as in Safari, with `canMakePayments()` true; but the system shows its payment sheet only for an
  app that holds the entitlement for it (its log: "not entitled for payment request"), which a signed distribution
  gets. So a session was cancelled within a fifth of a second of its start, in the user's own tab as in an agent's:
  a site showed a button that never worked. An interface that isn't there is the lesser difference. To switch on
  again with the entitlement; whether an agent's page may then bring up the sheet is decided then.
- **Push** is not offered either, for the same reason. Switched on, a page found `PushManager`; allowed to notify,
  its subscription failed with "no connection to push daemon": the system's push service serves Safari, and an
  app's web view has none, however it is signed. Asking to notify, and notifications themselves, work as before.
- On a secure page, 27 answers were compared with Safari's while Apple Pay and Push were still on. Nine of them were
  about those two. Of the other 18, 15 were the same; the three that weren't are the platform authenticator,
  conditional mediation with it, and `window.safari`. Used by a person in both, Digital Credentials answers as
  Safari's does.

## Consequences
- An action takes longer than back-to-back events did: a click by the pointer's way and its hold (tens of
  milliseconds), typing by its keys' rhythm. `instant` is there where that matters more.
- Private WebKit entries are used (the window-frame question, the simulated pointer move, move preparation, the feature
  switches, the loader default, the session's loader choice, the script call that takes no gesture), AppKit's entry
  that shows a list's menu, and WebKit's drag hand-over and drop report; each is checked to exist, and without it
  the page is as it was before.
- Tests that resolve made-up hosts or trust a test root keep the proxy's own client for the browser's requests
  (the system's client knows neither); the system's client is checked by hand against real hosts.
- A page's handler that runs on an event made by script (a list set from the page, an HTML5 drag) no longer has a
  gesture to spend, as with any untrusted event.
- IT-398 holds the pop-up list's pick: a person's events, no key, nothing on screen, and nothing stalls while it
  waits a hand's time (the user typing, another agent acting, the page closing). IT-399 holds the HTML5 drag (every
  drag event trusted, no `mouseup`, all four kinds of data at the drop, nothing left on the shared pasteboard).
  IT-400 holds a target brought by the wheel out of a box below the fold and from the side of a strip.
- IT-393 holds that reading a page is no gesture. IT-390 (`it390_a_page_sees_a_person`) holds the behaviour: it fails
  when a page can again tell a program from a person by any of the above, in an agent's tab on its stage, in one the
  user watches, and in a tab of the user's own that an agent was let into.

## Source and evidence
Measured on macOS 26.1 with Safari 26.1 as the reference, each fix alone and then in the product: an agent's tab
on its stage, one the user watches, a tab of the user's own that an agent was let into, the headless host, a
window the page opened, a frame of another site, with observe mode, with network contents, and with decryption.

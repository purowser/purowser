# D-47: Requests a page makes after its load

- Status: Decided

## Context
A site's API is mostly called after the page has loaded: a search when a button is pressed, suggestions while text
is typed, a sign-in form posted. An agent learning a workflow needs exactly those requests, and an agent finding out
why something failed needs their answers. For a host the proxy decrypts, the proxy has them. For HTTPS it only
tunnels (every host by default; HSTS-preloaded hosts always), it sees a connection and nothing in it. D-40 reads such
a page's traffic from the engine's Web Inspector, but only for a load: the capture reloaded the page, read what the
load requested, and detached. A request made after that was readable only with decryption on, and decryption puts
the proxy's own TLS hello and HTTP/2 preface in front of the site (D-44). A page on this Mac's own address (a local
development server) is reached past the proxy altogether, in either scheme: the proxy sees none of it.

## Decision
**A page an agent asks to watch keeps its Web Inspector attached, never shown, and every document, fetch and XHR the
page finishes from then on is recorded as an ordinary exchange of that page, read from the engine, without
decryption.**

- **Asking.** `net.watch` starts or stops a watch; `net.capture` reloads the page, reads the load, and leaves the
  page watched. Only the agent's own tabs, never a tab of the user's (even one lent to an agent, the in-browser
  assistant's too: a Web Inspector the user opened there is theirs), and only with the user's leave for network
  contents (`contents`, as for D-40). A page the proxy reads itself (plain HTTP, a host it decrypts) isn't watched:
  there is nothing to add.
- **Only a frontend it knows.** The set-up changes a few of the frontend's own functions; each is checked to exist
  first, and a WebKit whose frontend lacks one gets no watch (`unsupported`) rather than one a page could notice.
- **What is recorded.** Each finished document, fetch and XHR: method, URL, status, request and response headers,
  the request body, and the response body when it is text up to 1 MiB (kept as any other body, so only with
  `bodies` on). A request to a host the proxy reads itself is left to the proxy, so nothing is recorded twice. They
  are taken from the frontend when the agent looks: `net.list`, and the end of every action on the page, whose
  `requests` then list what it sent (a request sent during the action, or in its 1.5 s tail, is the action's). A
  request is taken as soon as it has finished; its response body, which the frontend asks the page's process for,
  joins it when it comes, so neither a list nor an action waits for it. The frontend holds at most 500 not yet
  taken.
- **Secrets.** As every exchange (D-39): cookies and credential headers become placeholders. A value an agent puts
  into a password field is masked like a given secret (`act.fill_secret`, a saved sign-in), and such a value is
  found in the forms a request sends it in too: as it is, percent-encoded as a form or a URL sends it, and escaped in
  JSON. Masking reads a text once, looking up the values that start at each place by their first bytes (it looked
  for every value through the whole text before: with 3,000 cookies known, 50 KB took about 8 ms, now under 1 ms).
- **Nothing a page can notice.** The frontend turns the console and debugger agents on for every page process it
  meets; a page could then tell (an object logged to a console that formats it, a `debugger` statement that pauses).
  They are kept off before the frontend starts (a script at the end of its document), and in every page process a
  navigation to another site brings. No page process is held at its start for the frontend. The frontend, though
  never on screen, is kept awake as a page on screen is: hidden, its process was put to sleep and its timers slowed,
  replies came late or were lost with the page they were for, and a page process held for it waited (a navigation
  to another site stood still). The requests themselves are the browser's: measured at a server, the same headers in
  the same order with a watch as without; the back-forward cache still restores pages.
- **When it ends.** When the agent stops it; 5 minutes after the agent last looked at the page's requests; when its
  last connection closes; when network contents is turned off; when the page closes; when the page's content process
  ends (its frontend hears nothing more; the inspector is closed when the page next loads, since closing does
  nothing before). At most 3 pages are watched at a time: a new watch of the same agent replaces its least recently
  read one, and one of another agent's is never ended for it.
- **Detaching** marks the frontend's document closed before closing it, so that a frontend attached again, which
  can answer from the old document until the new one has loaded, is set up in the new one.

## Consequences
- An agent sees what a press or typing sends on any site, the answer included, without the connection a site sees
  changing. Decryption is needed only to hold, change or mock HTTPS requests.
- A watched page costs a frontend of its own, about 150 MB, for as long as the watch lasts.
- A document a cross-site navigation loads in its new process is recorded without its body (the engine no longer
  has it when asked). So is, at times, a request a page sends as it leaves for another site: it is listed with its
  status, but its body went with the page's process before the frontend's question reached it.
- `net.capture` used to detach after reading; it now leaves the page watched. A workflow run that captures to learn
  its page's tokens again stops the watch at once.
- A page on this Mac's own address is watched the same way, HTTP or HTTPS (the proxy never sees it); before, the
  watch was refused there as a page "the proxy records", and nothing of its requests was readable.
- IT-396 holds the behaviour against a local HTTPS server reached through a tunnel; IT-401 a page on a local address
  over HTTP; IT-245 holds that a watched page, after a cross-site navigation, shows the same in its JS world as an
  unwatched one.

## Source and evidence
Measured on macOS 26.1: headers and their order at the server with and without a watch; a cross-site navigation
with the frontend hidden (held until the frontend was poked) and kept awake (about 0.4 s, as without a watch); a
console and a `debugger` probe in the page before and after such a navigation, after a reload and after a crash;
the back-forward cache; a page polling every second for five minutes, its requests listed each minute (the
server's count and the recorded count equal every time, 300 of 300; the frontend's process about 155 MB at first,
under 70 MB once the system had compressed it); the masker with 3,000 cookies and five given secrets.

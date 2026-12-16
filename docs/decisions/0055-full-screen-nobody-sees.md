# D-55: A full screen nobody is to see

- Status: Decided (built)

## Context
A page's element full screen moves its view into a window of the engine's own, makes that window key and asks the
system for full screen: a Space of its own, the menu bar and the Dock hidden, the keyboard taken. In a browser
nobody watches (a headless host, a background run) and in an agent's page, an agent's click on a player's button
(or a video ad started by it) did that to the person using the Mac, and the Dock could stay hidden after the
browser ended.

Turning full screen off for those pages would keep the screen clear, but a page can tell (`document.fullscreenEnabled`
false, `requestFullscreen` refused), which a person's Safari never shows.

## Decision
**In a browser nobody watches, no page's full screen reaches the screen; in a browser a person watches, only a page
known to be an agent's (or a user's tab lent to an agent) is held that way. Every other page, a popup's the browser
doesn't track included, goes full screen as it always has.** The engine's full-screen window is ordered in fully transparent
and deaf to the mouse, never key; its request to the system is answered at once as done, at the whole screen's size
and with no title bar over the page. When it ends, the call that would make the browser's window key and front is
skipped. The page sees what it sees in Safari: the promise kept, `fullscreenchange`, `:fullscreen`, the screen's
size, the same steps on leaving.

- A page held this way that is about to be shown to a person (its tab chosen, watched) leaves full screen first.
- Where the engine's full-screen window or the system methods it relies on are missing, a browser nobody watches gets
  element full screen turned off instead.
- A video's own full screen goes the same way (the engine routes it through element full screen). Picture in picture
  is not offered by the web view as configured, so no window of it can appear.

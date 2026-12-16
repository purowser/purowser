# D-56: The media of a tab opened behind

- Status: Decided (built)

## Context
A link opened in a tab behind the one the user looks at (from the page's menu, with the click that came with it)
could start playing at once: a video page was heard from a tab nobody had looked at. A browser built for reading
opens many tabs behind; each one starting to play is noise the user didn't ask for.

The engine offers no way to hold a page's media and let it go later. Suspending a page's media, or asking that only
a visible page play sound, both refuse the page's own `play()`: when the tab shows, nothing starts, and the user
has to press play in a player that had wanted to start.

## Decision
**A user's tab opened behind loads as before, but a player that starts in it is paused at once and plays when the
user first goes to the tab.**

- The hold is a script in the browser's own world, in every frame: a media element that starts while the hold is on
  is paused and remembered; when the tab is first shown they play again. The page's own world sees nothing of it.
- The tab is muted while held, so a sound played outside the page's document (or in a shadow tree, which the hold
  doesn't reach) is heard only once the tab shows. The tab's own mute is put back then.
- Only until the tab is first shown: after that, leaving it doesn't stop what it plays.
- Never an agent's tab, nor any page of a browser nobody watches: those work as a person's page does, unseen.
- A popup gets a script controller of its own: the one the engine hands it is its opener's, and the hold reached
  the opener's next pages through it.

## Consequences
- The page sees a play, then a pause, then a play when shown, as if a person had paused it.
- "Open Link" from the page's menu opens the link in the tab itself; the engine sends it as a middle click's
  navigation, which used to open it in a new tab behind.

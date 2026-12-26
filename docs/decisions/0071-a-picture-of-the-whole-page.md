# D-71: A picture of the whole page

- Status: Decided (built)

## Context
An agent could picture what is on the screen, and only into its conversation. A task that asks for a page as it looks, in
a file, couldn't be done: the picture had no file, and a page is longer than a screen. WebKit has no entry that paints a
page beyond its view: asked for a taller part, it leaves white what is below the screen.

## Decision
**`page.screenshot` takes `full`: the page from top to bottom, as it is laid out on the screen.** The view is made as
tall as the page for a moment while the page keeps its layout: what is as high as the window stays that high. Making the
view tall alone gives a page whose first part is as high as all of it. A PDF of the page, drawn into a picture, draws
icons as white boxes and squeezes a long page.

**The page is gone down once first, and back.** Many pages load a picture only when it comes near. The browser waits up
to three seconds for those that are on their way.

**What sticks is there once, at its place; what is fixed to the window's lower edge is at the page's end.** WebKit moves
such a bar only when the page scrolls or the bar changes, so the page is scrolled by a pixel before the view grows. Without
that, a bar was in the middle of the picture on some pages and at the end on others.

**The page notices.** It sees itself scrolled down and back and its window as high as the page, once each. It is where it
was after, however the call ends. The next call waits for that.

**Nobody sees it tall.** An agent's page is out of sight. When the user watches it, a still picture of it is over it until
it is back in its place. A place the window gives the page meanwhile is kept, and used after. The user's own page, lent to
an agent, isn't pictured whole while the user looks at it: it is scrolled for the picture, so the rule for actions holds.

**Card and code fields are dots in it**, as in every picture an agent gets (D-60). They are covered after the page was gone
down, so a field that came into the page on the way is covered too.

**At most 20,000 CSS pixels of a page are in one picture.** The answer says when the page goes on below, and when the page
itself doesn't scroll but a part of it does; that part is pictured as the screen has it.

**A picture can be saved** (`save`, `name`) into the agent's own folder, where `net.save` puts its files; the answer
has the path. The tools always save a whole page: one that long is no use to a model once it is scaled down.

## Consequences
- `_setFixedLayoutSize:` and `_setLayoutMode:` are WebKit's own, not public. Where one is missing the call
  answers `unsupported` and says to picture each screen.
- A page that sizes its parts by its window's height with a script grows with the view, and its picture shows them so.
- A page the user zoomed has the lines in it that it has on the screen, at its actual size: zoomed, WebKit lays a page
  out wider than the layout it is held to.
- A scroll bar that has a place of its own isn't in the picture; the page is as wide as it is beside it.
- A page the user zoomed into with a pinch, or that shows something in full screen, isn't pictured whole.

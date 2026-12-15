# D-51: A pinch the browser scales

- Status: Decided (built; on by default since it was used by hand on everyday pages)

## Context
A trackpad pinch on a page is the system web view's own gesture. On the macOS versions Purowser supports, that gesture
has three faults a person sees:

- **A pinch can start from the wrong scale.** It starts from the last scale it committed. The end of a pinch past its
  range (under the page's normal size, or over the most) is animated back for a quarter of a second before it is
  committed, so a pinch begun in that time, as a hand going back and forth does, starts from the scale before it:
  the page jumps, and the pinch seems not to answer.
- **The page slides while pinching.** The gesture draws the page as a picture, scaled and moved, and puts the page's
  scroll position right only when the pinch ends; parts fixed to the window don't follow. The page is seen hundreds
  of pixels off, then put back.
- **The end jumps.** The event that ends a pinch carries a step of its own, often a large one, and the gesture applies
  it at once.

Holding a pinch until the last one had settled, cutting its steps, or setting the scale after the end all failed on a
real trackpad: the web view's own reading of the scale is wrong exactly when it would be needed, and a scale set from
outside during the gesture is overwritten by the page's process reporting an older one.

## Decision
**The web view's pinch stays off. When the user turns the pinch on (Settings → Experiments), the browser scales the
user's pages itself.** Off by default at first, until it had been used by hand on everyday pages; on by default
since then (a settings file without the key means on).

- **The page first.** The web view still gives every pinch event to the page; a page that uses them (a map that zooms
  itself) keeps them. Only the events the page doesn't use are scaled by the browser.
- **One scale at a time.** Each step multiplies a target, as the system gesture does (a step out counts more than a
  step in), held between the page's normal size and three times it: the page never goes under its normal size and
  never bounces. A new scale is set only once the page has drawn the last one, and then only the latest target: a
  page that takes long to lay itself out gets fewer, larger steps and keeps a frame of its own between them, never a
  queue of scales. Whether the page has drawn is asked in the browser's own script world, which the page can't see.
- **The content under the fingers stays put.** The scale is set around the point that keeps it there (the web view's
  own "centered at" point is not a point kept in place, and has to be worked out; a PDF, which scrolls itself, takes
  the point differently from a page, and is given it the way it takes it).
- **Pages where no script runs** (a site that turns them off): the browser waits for the system's word that an update
  was shown instead of the page's frames. A page that answers neither within half a second no longer holds the next
  scale.
- **From what the page has.** A pinch starts from the page's scale at its begin: after Actual Size, a navigation, back
  or forward. The end event's own step is left out: the page stays where the fingers left it.
- **Actual Size** takes a pinched page back to its normal size, and so does turning the pinch off.
- **Only a page of the user's own that no agent holds**, decided at each pinch: never an agent's page, nor a tab of
  the user's while an agent has it lent, nor a view the browser doesn't know as a page.

## Costs
- A page lays itself out again at every scale, so the browser sets fewer scales than the fingers make steps: about
  twenty a second on a light page (the fingers' events come about sixty a second), about eight on a very large one
  (a long article of tens of thousands of words), where the pinch moves in visible steps. A busy page also hands the
  events back late (a fiftieth of a second typically, a tenth at worst there), never loses one. The system gesture
  scales a picture and is smooth at any size, with the faults above.
- A page sees every pinch event as a gesture event, and its visual viewport changes size with each scale rather than
  once at the end. Only on the user's own pages, and only when the user pinches.
- A two-finger double tap doesn't zoom.

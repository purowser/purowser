# D-46: Frames of another site

- Status: Decided (first part built: the view, and typing and pressing by ref)

## Context
A sign-in or a payment form is often another site's document in a frame of the page. The engine keeps the two
apart: the page's document can't read the frame's, nor the frame's the page's. The browser's helpers run in the
page's document and walk into frames through it, so they stopped at such a frame: it was one closed node in the
view, and an agent could press it by a point and nothing else.

## Decision
- **The browser reads a frame of another site itself**, by a call into that frame's own document, in the
  browser's own world there (the same helpers, defined once per document). The page's document is not asked and
  learns nothing of it; no message passes between the two documents, which the page could hear.
- **Which frame element holds which frame** is told by what both sides know: the element's name, and the size of
  the viewport it gives against the size the frame's document has. A frame that can't be told stays the closed
  node it was.
- **The view** shows what is in such a frame under the frame's node, each element with the frame's site
  (`frame`). Refs are the tab's own numbering, so an element of a frame is named like any other, and a ref names
  its frame.
- **Acting** is the same native pointer and keys. The element is located in the frame's document, the frame
  element in the page's (in view, nothing of the page over that point), and the point is the two together. The
  press waits until the frame's document has seen the pointer arrive at its own point: a frame taken for another,
  or one the page moved meanwhile, is located again and never pressed unseen.
- **What is asked about the element goes to the frame's document** for the whole action: its focus, its keys, its
  changes for the settle, and the guard on password, card and one-time-code fields.
- **Whose site it is.** What is typed into such a frame goes to the frame's site. A saved sign-in and a secret
  the user is asked for belong to the page's site and are not typed into a frame of another (`forbidden`, reason
  `frame_of_another_site`). A password typed there is in no view, read or result, as in the page.
- **No gesture is made up** in a frame either (D-44).

## Consequences
- A view of a page with such frames costs one more round trip per frame (six at most, 3 KB of view each).
- A frame that navigates is followed: its new document's elements get new refs, the old ones name nothing.
- Private WebKit entry: the frame tree (`_frames:`), checked to exist; without it such frames stay closed nodes.
- Not yet: selectors and names that reach into such frames (`wait.*`, `fill_form`, a selector target), frames
  inside frames of another site, a saved sign-in for the frame's own site, reading a frame's text (`tree.read`).
- IT-394 holds all of the above on a form served by the same server under its other name.

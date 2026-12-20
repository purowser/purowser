# D-46: Frames of another site

- Status: Decided (built: the view and the text; by ref, pressing, typing, hovering, checking, picking from a list,
  filling, a form's fields at once, focusing, scrolling and dragging)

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
- **Closed shadow roots.** The browser's own world reaches into them (WebKit's setting for a world, which its
  autofill uses; checked to exist): a frame, a field or a box drawn inside one is on the screen, so it is in the
  view. Where the engine lacks the setting, a frame the page's document can't see is stood for by the element that
  holds it, found by its size; a whole view looks for such frames.
- **Where a frame really is** is told by the pointer before the first press in it: the frame's document says where
  it saw the pointer arrive, and the difference from where the page's element says is kept (a border, padding, a
  transform, a holder). Taken while the page moved the frame, it is thrown away and asked again.
- **A see-through check box** (a radio button likewise) over a box drawn for it counts as shown where a press at
  its middle hits it: that is what a person's press hits.
- **The view** shows what is in such a frame under the frame's node, each element with the frame's site
  (`frame`). Refs are the tab's own numbering, so an element of a frame is named like any other, and a ref names
  its frame.
- **Acting** is the same native pointer and keys. The element is located in the frame's document, the frame
  element in the page's (in view, nothing of the page over that point), and the point is the two together. The
  press waits until the frame's document has seen the pointer arrive at its own point: a frame taken for another,
  or one the page moved meanwhile, is located again and never pressed unseen.
- **What is asked about the element goes to the frame's document**: its focus, its keys, its changes for the
  settle, the guard on password, card and one-time-code fields, the hold on a press that can't be taken back.
  The rule is one, at the lowest level: a question that names an element of such a frame is asked in that frame,
  or (one not asked of frames yet) refused; it is never asked of the page's document, which knows no such element
  and would answer as for nothing (no guard, no hold). Calls that aren't asked of frames yet are refused before
  they run (`unsupported`, reason `frame_of_another_site`).
- **Whose site it is.** What is typed into such a frame goes to the frame's site. A saved sign-in for the
  frame's own site goes into it (a provider's sign-in frame in a shop's page): the frame's site picks the sign-in
  and the user's leave, and its own address decides whether a password may go (https). The page's own sign-in,
  and a secret the user is asked for "for this page's site", are not typed into a frame of another (`forbidden`,
  reason `frame_of_another_site`). The user's policy for the frame's site counts for what is done there. A
  password typed there is in no view, read or result, as in the page.
- **No gesture is made up** in a frame either (D-44).

## Consequences
- A view costs more only where the page's own view lists such a frame: then a round trip or two per frame (six
  frames at most; frames of no size, a page's trackers, are never asked). What the frames add is a quarter of the
  view's budget at most (3 KB), shared among them. On fifteen public pages, news sites among them, the budgeted
  view listed no such frame and the cost was nothing; on pages that show one (a payment element, a human check, a
  video, advertisements) the first view took 10 to 90 ms longer on a test build.
- Advertisements in frames now show in a view, with their site.
- A frame that navigates is followed: its new document's elements get new refs, the old ones name nothing.
- Private WebKit entry: the frame tree (`_frames:`), checked to exist; without it such frames stay closed nodes.
- An element of such a frame out of sight comes into view by the wheel: the page until the frame shows, then the
  frame's own document (D-44); in a frame larger than the viewport, the page turns by its own wheel (over a place
  where the page itself takes it, a few strokes at most, waited for) until the element's point shows, and the frame
  is asked again where the element is; from script where the wheel isn't the way (a frame as wide as the page).
- A hover, a check box, a list's pick, a fill, a scroll and a drag by the pointer (an HTML5 drag there is untried)
  in such a frame go the way a press does: the
  element is located in the frame's document, the pointer goes to where the page shows it and the frame must see it
  arrive, and the points the frame's document gives (a wheel's place, a drag's two ends) are put in the page by the
  frame's place. A drag's two ends are in one document: from a frame to the page, or to another frame, is refused.
- A send held in such a frame (D-48) goes to the frame's site: that site's policy counts for the user's question
  (D-49, D-50) as the page's does, and the question names it.
- **Reading** (`tree.read`): the text of such a frame that holds a field a person fills in (a sign-in, a payment
  form) comes after the page's own, marked with the frame's site (`[In a frame of pay.example]`), 2 KB at most each,
  six frames at most; a frame with no such field (an advertisement) adds nothing.
- A form's fields filled at once (`act.fill_form`) are all in one document: fields of the page and of a frame, or of
  two frames, in one call are refused.
- **By selector, by words and by waiting.** A call on an element by a CSS selector (a target, a form's fields)
  that the page's own document doesn't match goes to the one frame of another site whose document does, by the
  element's ref there, so everything above holds for it (whose site it is, the user's policy for it, the guard on
  its fields). The page's own document comes first; a match in two such frames is refused, as which one is meant
  isn't said. Such a frame is placed when a call first reaches into it, also on a page no view has read yet.
  `wait.selector` and `wait.text` look in such frames too, listed again every half second as they often come late;
  gone is gone from the page and from each of them. A view's words (`find`) find what such a frame says. A page's
  `ready` note never waits for what came in a frame of another site.
- Frames inside frames of another site are left out.
- IT-394 holds all of the above on a form served by the same server under its other name; IT-395 a frame inside a
  closed shadow root with a border and padding, and a see-through check box; IT-436 every kind of action there, and
  the frame's site asking before a send; IT-501 a saved sign-in for the frame's site; IT-502 selectors, waits and
  words, the user's policy for the frame's site, and two frames that match.

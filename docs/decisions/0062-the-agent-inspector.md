# D-62: The Agent Inspector

- Status: Decided (built)

## Context
An agent isn't given a picture of a page. It is given a list: the elements it can use, each with a number, a role, a
name and the heading it stands under, or the page's words. The user sees the page and never the list, so what goes
wrong between the two has no explanation on the screen: a button without a name, a product listed under another one's
heading, something that lies over the thing to press, a press that waits for a yes. A person who builds pages can't
see what an agent makes of theirs either.

Five ways to show it were drawn: frames on the page, a panel that follows the pointer, a darkened page with only what
an agent can press lit, the text by itself, and the page beside the list. Side by side was picked: the one that
answers "what is given" and "where is it" at once. The others live on inside it.

The page must not change by being looked at. A page that gets narrower lays itself out again, and an agent is then
given other elements than it would have been.

## Decision
**View → Developer → Agent Inspector (⌥⌘A)**, or the eye in the bar of an agent's tab, opens a list beside the page,
on any tab. It follows the tab in front.

**The page keeps its size and is drawn smaller.** Its view sits in a container whose frame is the smaller place and
whose own measure is the page's. The page gets no resize, no changed media query, no other pixel ratio, and a press
lands where it is aimed, also an agent's while it is watched. (Scaling the layer moved the picture and not the presses;
the engine's view scale laid the page out again.)

**What it shows is an agent's own look, by the same code.** The list and the text come from the calls an agent's
`view` and `read` go through, in the words the MCP server writes. There is no second description of a page to keep in
step.

**It leaves no trace.** A look numbers elements with the numbers an agent's look would give them now, and gives none
of them out; the state token, the base of the next `since`, the numbers handed out in frames and what the page helper
remembers are as they were. An agent's session answers the same, byte for byte, with the inspector opened, pointed
at and closed between every two calls. The page hears nothing of it, but for the shortcut's keys, as it hears every key
while it has the keyboard; what the browser puts into it is in a world of its own, which the page can't see.

**What an agent was given is kept apart from what the page is now.** It opens on the page now, as an agent's first
look would have it. On an agent's tab that is **Live**, and **Last answer** is what the agent was last told of the page,
word for word: a look, a search, a reading, or what changed after its action (the answer's line about the action itself
isn't there). The ones before it are kept too, twelve at most, in memory, gone with the tab. What a client reads for
itself (`peek`) was never an answer and isn't shown as one. Which of the two the user picks holds for every page until
the inspector is closed. (At first it opened on the last answer, which by itself didn't say what it was for.)

**Looking gives nobody access.** What it finds on the user's tab goes to the panel and nowhere else. A private
window, the browser's own pages and sites the user blocks for agents are not looked at: the panel says why. Secrets
the browser knows are masked in it as they are for agents.

**The panel is a page of the browser's own**, served from the app at its own address, with nothing kept between two
times, able to load nothing, heard only from its main frame. What sites wrote is set as text.

**The page stays the user's to use.** Pointing at it lights an element in the list; presses, keys and scrolls go to
the page, as with no inspector. A button in the panel makes a click pick instead: it keeps the element it lands on, and
the page hears no pointer. (At first picking was on, and had to be turned off before the page could be used.) An agent's
tab stays read-only until it is taken over: until then a click on it picks too. A click that doesn't reach the page says
so under it for a few seconds, with the button that lets the next ones through (Take Over, or Use the Page), as the
agent's bar does on an agent's tab: else a page left in picking looks as if it had stopped working. ⌥ held darkens what
isn't in the list. While keys are typed somewhere that waits a moment, since ⌥ is also a part of typing.

**What an agent touched last has a frame for ten seconds**, with the agent's name on it. Then it fades: what the agent
did a while ago isn't what the page is about. The list goes on saying which element it was.

**It is careful with a page's time.** A page that changes by itself is looked at again after ten times as long as the
last look took. A scroll hides the frames and looks again once it stops.

**Tokens are an estimate**, counted by a rule for the kinds of words in an answer, since each model counts its own
way. Against a public tokenizer, eight of ten estimates on real answers are within 6 %.

## Consequences
- The Web Inspector, which takes room by resizing the page, and this one are one at a time.
- A page that takes long to look at (thousands of elements) shows its frames about half a second after it stops
  moving.
- Whatever changes an agent's look changes the inspector with it, and the tests that compare the two fail when a look
  begins to leave something behind.
- The first page it was opened on showed a fault of the list itself: a link that holds its own heading stood under
  the heading of the link before it.

# D-66: An agent's steps, with the page of each

- Status: Decided (built)

## Context
The Agent Inspector (D-62) showed the page as it is now, and as a second view what an agent was last told of it. That
answers what an agent has in hand. It doesn't answer what is asked afterwards: why a press went nowhere, what stood on
the page when the agent decided, what came of a step. The words of an old answer lie beside a page that has gone on since,
and the journal has the calls but no page at all.

A list of the steps in the panel, a strip of them under the page, and a page of its own were drawn. The strip was picked
for the inspector first, with the elements beside the page as before. In use its way in and out was a sign without a name,
and the strip has only signs, so the list of the drawing came in beside it.

## Decision
**The steps stand under the page, in words.** One sign for each, in the order they were made. A step is what an agent
decided on: an action, a look or a reading of its own, a script or a workflow followed by what it did there, and also the
user taking the tab over and giving it back. A press that was held until the user said yes is one step with the press that
followed. What an agent's tools look at by themselves, to say what an action changed, is the answer to that action.

**They have a name in the panel.** *Steps* stands before *Elements* and *Text*. It is the strip under the page and, beside
the page, the same steps in words. The other two are the inspector without the strip while the page is as it is now. At a
step they are that moment's elements and text, and the strip stays: it says which moment that is, and leads out. An
agent's tab opens on its steps, unless the user looked at something else last. A tab no agent worked in has the name
too, and says there that none did: a name that comes and goes reads as a fault. While a tab is looked at, nothing swaps
its view but the user.

**A long name is cut where it says least.** Sites give links and buttons names that say more than stands on them. In one
line of the list such a name is cut at its end. Where the words on the element are the name's last ones ("Toggle the menu
for the keyword …"), the cut took just them, and a row of steps read the same. There the line has them, after an
ellipsis: "…Limestone". What came before may be what matters ("I accept the new terms and wish to continue"), so it is
never left out without a word. Where they are the name's first sentence, what follows only tells what the press does to
the page, and the line has that sentence. Everywhere else the name is cut as before. The whole name is a pointer's move away, and it alone is what the journal, questions to the user, exports and workflows have. Of a
field it is never done: its words may be typed ones.

**Beside the steps the page is left as it is.** Frames around everything say what an agent has to choose from, which is
what *Elements* and *Text* are for. Beside the steps they only stood between the user and the one element a step is about.
So there only that one has a frame, with what came with the step, what is pointed at, and what an agent touched last.
Where there is no picture of a moment the frames are all there is to see, and they are all drawn.

**Choosing one takes the page back to that moment.** *Before* is the page the agent had when it decided, with a frame
around what it went for. *After* is what came of it. The picture of then lies over the page, which goes on underneath, with
the frames, the list and the text of then. In *After* the text is the answer the agent got, word for word. Under the page
stands what is worth knowing about the step: what lay over a button, what was new afterwards, what the user was asked and
said, and the call. This takes the place of *Last answer*. *Back to Live* leads out again.

**What came of it is shown first.** That is what one looks for in a step that worked. One that failed, was held or refused,
or waits for the user opens on the page before it: what lay in the way is to be seen there, and often nothing came of it.
A side the user chooses holds for the next steps, until they are back at the page as it is.

**The past says that it is the past.** The address field and the agent's bar show how things are now, also while a moment
gone by is shown: they are what the user acts with, and the bar's button may be the one that answers an agent. So the
picture itself has a tag: which step of how many, before it or after it, and the address of then where it isn't the
one in the field. Without it, an address beside a page that wasn't its own was taken for a fault. The tag takes no room,
and stands at the foot of the page where the element looked at would be under it.

**A picture of the wrong moment is worse than none.** A moment belongs to a step only if nothing was done on the page
between the two. The page does what it is asked in turn, so once it was asked to paint, the picture is of before whatever
comes next. When an action begins, or the user takes the tab, before that point, what was read of the page is dropped. The
page is pictured then as the action finds it, right before it is told what to do. Where a step still has no moment of its
own, the nearest one is shown and the step says so.

**An agent isn't kept waiting for it.** A moment is taken once its call is over and the page has been left alone for
60 ms, and encoded on a thread of its own. After one that an agent ran into, the next waits twenty times as long as that
one took. Only the picture an action finds is taken as a call begins. On large pages an agent's calls took as long with
all of this as without it, so it is always on in agents' tabs, whether the inspector is open or not.

**What comes late still belongs to its step.** The page is looked at again a second and a half and five seconds after the
last step, and after half a second if there was nothing on it yet. A tab of the user's that an agent works in isn't while
they have it in front: what they do there came of no step.

**It is kept in memory and nowhere else.** For a tab that is 300 steps and 8 MB of pictures, elements and answers, over all
tabs 64 MB; the oldest moments go first. It stays while the tab sleeps and goes when the tab is closed. When the Mac runs
short of memory the older pictures go, and when it is nearly out, everything but the sentences.

**It holds no more than an agent may see.** The look is the inspector's (D-62) and leaves no trace. What was typed into a
field stands in the call as its length only. What is in a field for a card or a code is drawn as dots in the picture, as in
the ones agents get, and the secrets the browser knows are masked in the text. Nothing is taken of a page agents may not see.

## Consequences
- Agents that work without a pause leave steps without a moment of their own. The more an agent thinks between two steps,
  the more there is to see.
- A browser without windows keeps nothing of this: there is nobody to show it to.
- Looks leave no trace in an agent's session, so there are more of them now without its answers changing. The tests that
  compare the two run with steps being chosen between every two calls.

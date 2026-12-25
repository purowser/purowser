# D-67: What an agent did, as code that does it again

- Status: Decided (built)

## Context
What was done on a page is worth keeping in a form that runs: as a workflow for the next time (D-34), as a test, as a
program in somebody's own project. The journal has the calls. It doesn't have what makes them repeatable: a call names its
element by a number that is gone with the page, and what was typed isn't kept, on purpose.

The first exports took an element's name from the agent's last view. That lost what a tool's own answer had told of,
everything in a form filled in one call, keys, hovers and boxes unticked, and of two buttons with the same name it took the
first.

## Decision
**The page says how an element is found again, right before each action.** The last look over the page already has every
element's role, name, link, item and heading, so an agent that goes by what it saw waits for nothing more. A control that
look didn't have, one a script picks by a selector or one that came since, is looked for once, without a trace for the agent.
Kept with the action are the role and the name, and only where a search for these comes to more than one element also what
tells it apart: the heading over it and which one of those left it is. Of an element in a list the item is kept too, by words
no other item has. Everything that looks for elements looks in this order, a workflow as well as the code.

**Names lose what counts.** Of "Cart (3)" it is "Cart" that is looked for. A number that tells an element from its
neighbours stays: "Page (2)" next to "Page (3)".

**In one item of many, an element is found as it would be in any other.** By its name if the others have it too, else by
what such links have in common in their addresses, else by its place. So a workflow finds the button of another post than the
one it was learned on. It asks which post once (D-36), and not at all for what only one has.

**What was typed stays out.** It is a parameter: with a value where it is one of the caller's inputs, which are compared
through a keyed digest in memory, and empty everywhere else. A secret is filled in again the way it was, by the browser from
a saved sign-in or by the user, and never by the code.

**What was held is held again.** The code confirms nothing by itself that the browser held as sending, posting, buying or
deleting. A program asks in the terminal with the browser's own words, a script wants it in its arguments, and a test that
runs where nobody can be asked has to be allowed from outside, in the way sessions without windows are. The test says so
before its first step.

**It begins where the agent began.** A page the agent opened is opened again at the address it asked for. A page it was
given, by the user or by a page that opened it, is opened at the address of the first action there. Where that action was to
go to another address, it is that one: what the user had in the tab before is nobody's business. Only what was done since the
browser was started counts: tabs get their numbers anew with each start, so an older entry is of another page.

**The user has it as well.** The Agent Inspector makes the same code of an agent's steps, and a workflow. In that one, what
the agent typed or chose is a field to fill in before a run, where an agent's own workflow asks for it on the way. It ends
with all the page says, since the tab goes when the run is over. The user gives it a name, and a name that is taken is
refused: under it an agent would have found another workflow than its own.

**Nothing is left out in silence.** What no step can do stands as a comment at its place, and in the notes. So does the time
the user had the tab, since nothing says what they did in it.

**The code is read by people.** It has only the helpers it uses, in one file that needs the published SDK and nothing else.
The page's words go into it as literals, escaped so that none can end one or hide in it.

## Consequences
- The journal's entries are longer by the element's address, a few hundred bytes for an action in a list, and by the
  address of the page.
- The code is as good as the names on the page. Where a site gives its controls none, it goes by addresses and places.
- A page that loads its list differently each time needs a look at the result; the check at the end says whether it got there.

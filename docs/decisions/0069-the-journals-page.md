# D-69: The journal's own page

- Status: Decided (built: `purowser://journal`)

## Context
The strip of steps (D-66) belongs to a tab: it answers what an agent did here, while the tab is open. What was done
yesterday, by whom, in which tabs, and whether anything was sent, had no place but the command line. A journal can be
kept (D-68), so there has to be somewhere to find the kept ones.

## Decision
**A page of the browser's own, a list beside what is chosen in it.** One row for each piece of work (D-68), the latest
first: the site it was mostly on, the agent, how many steps, how often the user was asked, how many failed. It is one of
the pages of D-59, with the same guards: agents never open or read it, and a web page can't lead there.

**The same words as in the strip.** A step reads the same in both, from the same function. The page is made of the journal
alone, so it has no pictures and no lists of elements: those are in memory only and go with their tab. While the tab is
there, a button leads to it and opens the strip.

**The journal says what the user needs to know afterwards.** An entry has whether the user was asked, and what they said;
whether something was let go that can't be taken back; and for a step that failed, the reason and what lay over the
element. A call that was refused before the page was asked names its element as well.

**An agent's own requests are in it.** Sending a request from a script or through a tool changes a site as much as a press
does, and used to leave no trace. Every request that a site wouldn't take as a mere read has an entry now, with its method
and address and the length of what was sent. Reads have none: they change nothing, and there are many.

**Asked of the user is only what can't be undone.** Deleting a journal is confirmed by the browser, not by the page.
Clearing a span of time leaves the kept ones unless the user ticks that they go too.

**It can be done again from there** as from the strip (D-67), also when the tab is long gone. A piece of work may have had
several tabs. Code is made of one of them, the one with the most steps unless the user picks another.

**The browser answers from another thread.** Reading a long journal takes longer than a window may stand still, so the
page's requests can be answered later. What is known of a piece that has ended is remembered while the browser runs.

## Consequences
The page asks every two seconds, while it is in view, whether the journal has gone on, and draws only what changed.
Entries of earlier versions have none of the new facts: their steps say less.

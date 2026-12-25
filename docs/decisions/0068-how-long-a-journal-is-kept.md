# D-68: How long a journal is kept

- Status: Decided (built)

## Context
The journal of what agents did was deleted entry by entry, seven days after each, when the browser opened. Now the user
reads it (D-66) and makes code of it (D-67). They have to know when it goes, be able to keep one, and have a say in how
long the rest stays. An age counted for each entry can't be told in one sentence, and cuts a piece of work in half.

## Decision
**A journal is one piece of work.** What an agent did without a pause of half an hour, and within a day, belongs together
and goes together, in all its tabs. Once the browser was closed the next piece begins: page numbers start over with each
launch, and in one journal the same number would mean two pages. The pieces have a table of their own: the agent, the first and the last entry, the time
it counts from, and whether the user keeps it. An agent's entries of one piece follow each other, so the entries
themselves have nothing added.

**Thirty days after the last entry, unless the user chose otherwise** in the settings: 7, 30 or 90 days, a year, or never.
Any other number in the settings file holds as well.

**A date that was said is not moved further away by a setting.** Each entry gives its piece the time the settings say then.
A longer time chosen later is for what comes later; a shorter one is for all, since who chooses it wants less kept. If that
would delete something at once, the browser asks first. The date moves only with new work.

**What the user keeps stays** until they delete it: not age, not the size cap and not Clear Browsing Data takes it. What is
kept has its own part of the size, so that keeping much doesn't leave the rest less room. If it is no longer to be kept, its
time counts from that moment.

**Cleared means gone from the file.** Deleted entries are overwritten, the file is made smaller, and the log beside it is
emptied. Clearing takes the entries from the chosen moment on, and what the inspector had in memory of them. The ids of
finished requests stay for their day: without them a repeated call would do its work twice.

**Nothing is deleted while the settings aren't known.** They are read before the journal is opened. If the file can't be
read, the user may have chosen to keep everything.

An agent hears of a gap (`complete: false`) in its own entries only, not of another's.

## Consequences
Old entries are looked for when the browser opens and every hour. Entries that an earlier version wrote get their pieces
when this one opens the journal, by the pauses between them, each with thirty days.

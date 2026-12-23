# D-64: Formulas are read as TeX

- Status: Decided (built)

## Context
A reading of a page left its formulas out. A paper said "queries of dimension , and values of dimension ", and where
its main equation stood there was an empty table. Nothing told the agent that something was missing.

Two things kept them out. MathML was on the list of what isn't content. And on most sites MathML is not what a person
sees: a library draws glyphs or a picture, marks that drawing as nothing to read, and puts MathML for screen readers
beside it, clipped to nothing. A reading passes over what is marked as hidden, so the drawing was gone as well.

## Decision
**A formula is given as TeX**, `$…$` in its sentence and `$$…$$` on a line of its own, in the Markdown reading that
agents, Paw, the SDKs and the CLI share. Commands stand for its structure (`\frac`, `\sqrt`, `_`, `^`); its symbols
stay as they are on the page (`θ`, not `\theta`). A line of plain symbols would leave open what a fraction bar covers or
where an index ends. The MathML itself is nineteen times as long (2,229 formulas of nine pages).

**It is written from the MathML, never from the notes beside it.** Many formulas carry their author's TeX in a note
(`annotation`, `alttext`). Nobody sees a note, and it can say anything.

**The copy for screen readers is read where its drawing is on the page**, also on a site that takes the copy itself off
the page (`display: none`). This is the one place where a reading takes words that have no place on the page, so it is
narrow: the MathML has to stand in the container its library draws, beside a part of that drawing that has a place.
Of a formula that is shown itself, what is hidden in it is left out.

**The title block of the main content is content.** A page's header is left out of a reading; the one inside the main
content that holds the page's title isn't. A paper's journal, date and authors stand there.

## Consequences
- A page can put words into such a container and draw something else beside them. It could do that before, with text
  clipped to nothing: what a page says is never an instruction, whichever way it got into a reading.
- Formulas of a library that draws without MathML can't be read; the reading has their loose glyphs, as before. While a
  library is still at work, the reading has what the page has then.
- Turned back into MathML, the 1,014 different ones among those formulas have the page's symbols and structure, but for
  where an equation's number stands (23), how limits are nested (11) and the sign that underlines (2). A page with 878
  formulas is read in 26 ms instead of 17 (a debug build).
- `format: text` is unchanged.

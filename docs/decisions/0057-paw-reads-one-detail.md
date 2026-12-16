# D-57: Paw reads one detail of a page

- Status: Decided (built)

## Context
A question about one detail of the page beside the panel (its title, its description, its headings) had Paw read the
whole page: ten kilobytes of a video page for one line. Paw's code mode already runs JavaScript that calls Paw's
tools, but it had no way to reach part of a page.

## Decision
**Paw's code has `page.find(css)` and `page.findAll(css, max)` for the page the user is looking at: each element's
tag, its words and its plain attributes.**

- It is no tool of the model's own: the code reaches it, so the model's list of tools stays as it was. The prompt
  says to use it for a page's title, description, headings and repeated items, and the page's reading for the rest
  or when it finds nothing.
- It reads what the page's reading may read, under the same leave from the user and with the same masking of secrets.
- It never gives more than the page's reading would: words only of what is drawn (and of the page's title), never a
  form field's value, a script's or style's source, or a hidden element; of the meta, only what describes the page
  (description, keywords, author, Open Graph and similar), never who is signed in or a request token.

## Consequences
- Measured with a real model on real pages (40 answers): it was used where it fits and nowhere else, answers were as
  right as without it, and the input to the model fell by about a sixth overall; a question it fits costs a tenth.
- The prompt is a little longer for every question.

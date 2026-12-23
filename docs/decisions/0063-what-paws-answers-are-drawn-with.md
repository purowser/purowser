# D-63: What Paw's answers are drawn with

- Status: Decided (built)

## Context
A model writes its answers in Markdown, and it knows more of it than Paw showed: a table came out as lines of bars, a
formula as its LaTeX, a diagram as its source, a list in a list as one flat list.

The panel is a sensitive place to draw in. At its own address it can ask for the browser's tools, the kept chats and
the model, and what it draws was written by a model that has just read a web page. Whatever a page can talk a model
into writing has to stay something to look at. Paw's rule for that is old and simple: nothing the model writes is ever
turned into markup.

Libraries that draw formulas and diagrams work the other way round. Most answer with markup, and a diagram library
needs a page to measure its words in.

## Decision
**The rule stays.** The panel reads the Markdown itself and builds nodes whose text is set: headings, nested and
numbered lists, task lists, tables, quotes, asides, folded parts, code. A tag in an answer is text, but for a dozen
that only style words, taken without their attributes. A link is a button that asks the browser to open an address, and
the address is in its tooltip. Words that read as an address are shown only on a link that goes there; on any other the
address itself is shown. A picture from elsewhere is a link as well: showing it would tell its server that the answer was
read, and with an address made for the purpose, what was in it.

**Formulas become MathML**, which WebKit draws by itself, in the Mac's own face for it. The library builds nodes;
commands that point somewhere are refused.

**Diagrams are drawn in a worker that can reach nothing, and shown as pictures.** The library needs no page. Its file is
served with a content policy of its own that allows nothing at all. That matters because a worker is at the panel's
own address: under the panel's policy it could ask the browser for its tools (a test tries ten ways out, and under the
panel's policy the first ones work). What it answers with is the text of an SVG, and the panel shows that as a
picture: in a picture no script runs and nothing is loaded. Small drawings a model writes itself are shown the same
way.

The other ways were to clean the markup before it goes into the panel, which has to be right every time, and to draw
in a frame without an address, which is a whole page more, with a page's abilities.

**Data has blocks of its own**: charts, key figures, cards, timelines, progress, pros and cons. The model writes JSON in
a fence and the panel draws it, so the model gives names, numbers and addresses and nothing about how they look: no
colour, no size, no markup. A chart is also a tool, for numbers the model's code has found: those are drawn as they are
and never written out again by a model. What isn't known is left out of a drawing and never drawn as zero, and what is
left out for want of room is counted. Every chart can be read as a table.

**What can't be drawn shows its source, and why.** A drawing that takes longer than eight seconds is given up and its
worker ended. Text that would take the reader deeper than a dozen blocks in each other is left as text.

**An answer is drawn while it is written, block by block.** Only the block being written is drawn again: what stands
above it keeps its place, its selection and what was opened in it. Formulas, diagrams and the colours of code come
when their block is whole.

**Money is money.** "It costs $5 and $10" has two dollar signs and no formula. A formula's signs touch what they hold,
no letter or number touches them from outside, and what they hold isn't words.

**Copying goes through the browser**, on the user's press of a button at the block: code as it stands, a table as cells
a spreadsheet takes, a diagram's source.

**The model is told what is drawn**, in its instructions, with the advice that the chat is narrow and that a sentence is
often better.

## Consequences
- Three libraries come with the app, each fetched by the panel with the first block that needs it. The diagrams' is the
  largest (2.6 MB, carried packed as 0.7 MB). Their notices are on the page About Purowser.
- The library's kinds of diagram are all there. Eighteen of them were looked at in the panel, in its colours, light and
  dark. They are drawn again when the Mac changes between the two.
- A chat kept earlier is drawn with what is new when it is opened again: what is kept is the model's text.
- A chart has eight colours in a fixed order. They were chosen by computing: neighbours differ clearly in normal sight and
  with each of the three kinds of colour blindness, on the light sheet and on the dark one. A ninth series is in the
  table only, and the chart says so.
- Code is coloured in 36 languages; in any other it is shown plain.

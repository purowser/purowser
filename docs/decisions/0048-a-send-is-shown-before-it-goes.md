# D-48: A send is shown before it goes

- Status: Decided

## Context
Some actions can't be taken back: a message sent, a comment posted, an order placed, an account deleted. An agent
that clicks the wrong button, or the right one with the wrong text in the form, does harm no later step undoes. The
browser already holds such an action until the caller confirms it: the click (or Enter in a field of the form) is
answered with what would go out and a key, and only the same action with that key goes ahead. Two gaps cost agents a
turn or let a send slip past:

- A form that posts sends whatever its button says ("Request access", "Continue", "Save"). The hold caught it, but a
  client could only learn of it by clicking once and being held: one more model turn for every such form.
- A line break typed into a one-line field is Enter. Typed text with one sent the form without the hold.

## Decision
**Every action that can send is held by one rule, in the browser, and a client can see what that rule would hold
before it acts.**

- **The rule.** A click on a button whose words name a send, post, purchase or deletion; a submit button of a form
  that posts, whatever it says (a sign-in has its own flow); Enter in a field of a form that has either. Enter by any
  of its names (Return, the keypad's Enter) is Enter, with any key held with it, except one case: Shift+Enter alone
  in a text area or an editable region is a new line, as in a message box, and isn't held.
- **Seen ahead.** `tree.sends` answers, for a field, which button sends its form and what the form holds as it would
  go, by the same rule. The MCP server shows it after `type` into such a field (all of it once no text field of the
  form is empty, otherwise which button sends it) and after `fill_form`, so the model can check it and make its
  first click with `confirm: true`.
- **The key stays with the held action.** `tree.sends` never carries the key that lets the action go: only the held
  action's own answer does, so a client that never saw what would go out can't send it. A client that confirms
  (`confirm: true` in the MCP server) has the action held once more and goes ahead with the key that hold returns,
  for the form as it is at that moment.
- **No way around it.** Typed text (`type`, `fill_form`) with a line break in a one-line field whose form would be
  held is refused before a key goes: the text without it, then Enter, which is held.
- **Workflows.** A learned workflow's own steps, approved as a whole, aren't held step by step (unchanged).

## Consequences
- A typical form task takes one model turn less: fill, look at what would go, click with confirm.
- Each `type` into a field of a form that sends costs one more look at the page (its whole tree), only then.
- The assistant in the browser keeps asking the user before such a step, with the same preview.

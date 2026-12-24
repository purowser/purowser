# D-50: The user sees what an agent sends

- Status: Decided (built)

## Context
D-48 holds every action that can send (a post, a message, an order, a deletion) until the caller confirms it with
the key the hold gave. The caller is the agent: it checks what would go out and confirms it itself. A wrong text, or
text a page talked the agent into, still goes, and the user learns of it afterwards. The built-in assistant already
asks the user in its panel before such a step; agents driving the browser didn't.

## Decision
**Before an agent's confirmed send goes, the user sees what goes and where, and says yes. A setting (D-42), `sends`,
says whether it asks.**

- **What it shows**, in the window's bar: the agent, the site, the button, and what the form holds at that moment,
  field by field. Line breaks and direction marks in it are drawn as visible marks (⏎, ⟨RTL⟩, ⟨LTR⟩), so the text
  can't draw a second line in the bar or turn itself around. A password field is never shown. A text too long for
  the bar is cut, and says so, with a way to see all of it. A send that isn't in a form (a message box with its own
  Post button) says that what goes can't be shown there, rather than showing nothing as if nothing went.
- **What a yes lets go: what the form holds at the press.** Before the user is asked, the browser takes one
  snapshot of the form in its own world: every field, its hidden ones included, and where the form goes (its action
  and method, the button's own). The snapshot never leaves that world: a password in it is compared, never shown or
  handed out. The form is then read again for the bar and must still be what the agent confirmed. On the yes the
  browser presses; a listener on the window's capture phase compares the form with the snapshot when the press's
  click reaches it, and again when the form submits. If anything differs, the event is stopped there and nothing
  goes; the agent is told which field changed (by its name, and whether it was hidden, never its value) or that
  where the form goes changed. A no, no answer, an error, a page that left: the listener is taken off with the send,
  and never outlives it. It stands where the events are: at the window of the document the form is in (a frame's events
  don't come to the page's window), and at the root of the web component that holds the form (a `submit` doesn't leave
  it). The snapshot has the fields that components in the form draw too, since the user is shown them. The form is read
  past the page's own names (a field named `elements` or `action` stands in for the form's property of that name in
  every world). Only a send the user is asked about is compared: with `allow`, D-48's hold is the check, as before.
- **What it doesn't catch.** A rewrite before the click reaches the window (on the press's mousedown, or in a
  listener the page put on the window first) is caught, and so is one before a form's own submit. A handler that
  rewrites the form and then sends by script (`fetch`, `form.submit()` after the click went by), or a rewrite in the
  page's own submit handler, is not: the browser sees no event of the send after it changed.
- **The setting `sends`**, with D-42's answers: `ask` (the default), `allow` (D-48's hold only, as before), `refuse`.
- **One question per send.** A site whose agent policy asks first (D-49) asks here, at the send, whatever the setting,
  and not again for the click that sends. "Always for this site" in the bar lets that send go and the site's later
  sends go without a question, kept with the site's policy where the user sees it and asks again (the site panel,
  `pw site-policy <site> sends-ask`). A permission, it holds for the site the question named only: not its
  subdomains (a policy that restricts holds for them), and in a frame of another site, for the frame's site while the
  page's own policy doesn't ask first. A send in a frame of another site (D-46) goes to the frame's
  site: its policy asks too, and the question names it.
- **The assistant** asks in its own panel, as before, with the same list as the bar; it is not asked twice.
- **With no one to ask** (headless, or no dialogs), `ask` refuses: an unattended agent never sends by default. The
  user lets unattended sessions send in one of three places, which agents can't reach: `purowserd --approval
  sends=allow` for every session a daemon starts, `pw approval sends allow` for a profile (with or without the
  browser running), or Settings → When an agent asks, in the browser. Test runs and benchmarks set it explicitly.
- **Workflows.** A learned workflow's step that sends (D-38) asks the same way when it runs: the run's
  `allow_side_effects` stands in for the agent's confirm, not for the user's yes. A no stops the run there; the
  step counts as started, so the run isn't resumed past it (a new run asks again). A line break typed into a
  one-line field whose form sends is refused in a workflow's step as in an agent's own call. Not covered: a data
  step that posts and is declared a read (`read: true`), which is the agent's declaration.
- **The confirm step stays.** The agent still sees what would go and confirms; the user's yes comes after it, so an
  agent never sends what it didn't check, and a user never sees a send the agent didn't mean.

## Consequences
- An agent's post, message or order on a watched browser waits for one answer from the user.
- Unattended sessions and bots must opt in (`sends=allow`), or their sends are refused.

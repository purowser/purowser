# D-50: The user sees what an agent sends

- Status: Decided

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
- **What a yes lets go: what the form holds at the press.** One snapshot of the form, its hidden fields included, is
  what the bar is made from and what the press is compared with. On the yes the browser presses; a listener in the
  browser's own world, on the window's capture phase, compares the fields when the click (or the Enter) reaches it
  and again when the form submits. If anything differs (a page that rewrites the text when the press begins), the
  event is stopped there and nothing goes. A change, a page that left, or no answer: nothing goes, and the agent is
  told why.
- **The setting `sends`**, with D-42's answers: `ask` (the default), `allow` (D-48's hold only, as before), `refuse`.
- **One question per send.** A site whose agent policy asks first (D-49) asks here, at the send, whatever the setting,
  and not again for the click that sends. "Always for this site" in the bar lets that site's sends go, kept with the
  site's policy where the user sees and changes it. A send in a frame of another site (D-46) goes to the frame's
  site: its policy asks too, and the question names it.
- **The assistant** asks in its own panel, as before; it is not asked twice.
- **With no one to ask** (headless, or no dialogs), `ask` refuses: an unattended agent never sends by default. The
  user lets unattended sessions send in one of three places, which agents can't reach: `purowserd --approval
  sends=allow` for every session a daemon starts, `pw approval sends allow` for a profile (with or without the
  browser running), or Settings → Agent Approvals… in the browser. Test runs and benchmarks set it explicitly.
- **Workflows.** A learned workflow's step that sends (D-38) asks the same way when it runs.
- **The confirm step stays.** The agent still sees what would go and confirms; the user's yes comes after it, so an
  agent never sends what it didn't check, and a user never sees a send the agent didn't mean.

## Consequences
- An agent's post, message or order on a watched browser waits for one answer from the user.
- Unattended sessions and bots must opt in (`sends=allow`), or their sends are refused.

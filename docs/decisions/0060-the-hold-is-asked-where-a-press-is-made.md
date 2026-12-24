# D-60: The hold is asked where a press is made

- Status: Decided (built)

## Context
D-48 holds a click on a button that sends, posts, buys or deletes, and Enter in a field of a form that has one,
until the caller has seen what would go; D-50 asks the user before it goes. A review of both found the rule sound
and the places it was asked too few:

- Two calls asked it (`act.click`, Enter in `act.press`). Anything else that ends in a press went around it: the
  click that `act.type` and `act.press` focus their target with, a drag that ends where it began, a click at a
  point, a click on the text inside the button, Enter or Space once the button has the keys.
- A request an agent sends itself (`net.fetch`, `net.send`, `net.replay`) was asked of the user only for the
  built-in assistant.
- The rule knew a button by a short list of words and three roles. "Remove account", "Ödeme Yap", "SİL" in capitals,
  a clickable `div`, an icon button, "OK" in a dialog that says what is deleted: none was held.
- Any form with a password field counted as a sign-in. Enter in a form with no button, or in a message box with no
  form, sent unheld.
- Three places asked "is this a card's or a code's field", each with its own few patterns; a key pressed with
  Shift typed into a field the guard knew.

The rule for the fix: **holding something safe costs a question; something that changes a site and
isn't held is the fault.**

## Decision

### One rule, asked where the press is made
- A press of the pointer's button needs **leave**, a value only the rule gives: to a call that carries `confirm`
  when what it presses was shown and confirmed, to a call that doesn't when the rule holds nothing there. A call
  without `confirm` that would press something held is refused, and told the way that works (`act.click`).
- The rule is asked about **the element the press lands on**: the nearest element around the target that a press
  acts on (a button, a link, a role, a handler in its markup, or the one the page gave a pointer), whatever named
  it: a ref, a selector, a point, the text inside. A field text is typed into is itself: a press there puts the
  caret, whatever stands around it.
- "Around" is as the page is drawn: out of a web component to what it stands in, and from what was put into one (a slot)
  to the control the component draws around it, closed roots included. A point is what stands deepest there, also inside
  a component and in a frame of the page's own site.
- What is shown, and what the user's yes guards (D-50), is that same element: of several buttons that look alike,
  the one the target names.
- A drag whose two ends are in one pressed element is a click on it.
- Keys aimed at a button or a link reach it without a press (as the Tab key gives them). Enter and Space there are
  a press and are asked about as one; a typed space or line break there is refused.
- A press inside a form that posts, on something that isn't its button, is let go and watched: if the form is
  submitted by it after all (a handler), the submission is stopped, the call says so, and the element is held from
  then on.

### Requests an agent sends are sends
- `net.fetch`, `net.send` and `net.replay` answer `needs_confirmation` for a request that isn't a read, with the
  method, the address and the body, and a key for exactly those; with the key, the user's `sends` answer is asked
  as for a button. A read: GET, HEAD or OPTIONS to an address that doesn't name an action, or a POST whose body is
  a GraphQL query.
- A page's own request that isn't a read is not rewritten unseen on its way: changed with `net.resolve`, it is the
  agent's own send, shown and asked as one; a rule, which changes requests later and unseen, names a reading
  method.
- A workflow's request step that isn't a read needs no key (the run stands in for the agent's look, as for its
  presses) and asks the user at each run, with the request as it goes; their "Always for this site" covers the runs
  after. Unattended, with `sends` on ask, such a step is refused: a workflow that reads through POST (a search)
  runs unattended only where the user allowed sends, for the site or for all.
- The page's own "are you sure?" (`confirm()`): answering yes is the send, and asks the same answer. A site's
  permission (camera, microphone, notifications) is never an agent's to give.
- A page reached by posting a form is loaded again by sending the form again: an agent's `page.reload` of it asks
  the same answer. A page that was read reloads as ever.
- The built-in assistant asks in its own panel, by the same rules: its requests are read by the same rule, and a
  yes to the page's question or a reload that sends is asked there.

### What the rule reads
- **Words**, in any case and with or without accents ("SİL", "Gonder"), in the maintained languages and the common
  verbs of five more. A word that is as often a name as a command holds only as one: "Order now" and "Place order"
  hold, "Order history" doesn't; "Cancel subscription" holds, "Cancel" doesn't; "Report user" holds, "Report a bug"
  doesn't; "Confirm" holds, "Confirm my choices" doesn't.
- **Anything pressable**, by its name; a long name on an element with no role of its own is what it holds, not a
  command.
- **No name**: what the page calls the button in its own code (its action, its id, its icon).
- **Where it stands**: "OK", "Yes", "Continue" under the heading of a dialog or a form that names a send (never a
  cookie notice). A box without a heading is asked for the one around it: a form in the dialog that asks.
- **Web components**: a name is the words an element shows, those a component in it draws and those put into its slots
  included, and so is a heading. The name by the element's own tree alone is asked besides, so that a component's words
  (a number beside "OK") never make less of it. A button without words of its own is also known by what the page calls
  the components drawn in it (`name=trash`) and the component whose only control it is. A component's button belongs to
  the form it stands in for Enter; pressed, it is watched as above, since the component sends the form by its script.
- **Where it goes**: a link or a form whose address names an action (`/delete`, `action=trash`, `logout`), a link
  given a method that isn't GET, a GET form whose chosen option names an action.
- **A chat's box**: Enter in a field of many lines that its name or its code calls a message box (`user-prompt`,
  "Ask anything"), in a form of its own or in none, whatever the button beside it is called.
- **Choices**: a check box, a switch or an option that acts as it is made and names a send, or whose own handler
  submits a form that posts. A key that makes such a choice (a letter or an arrow in a list, an arrow on a radio
  button) is the same act. A choice in a posting form whose handler sends nothing is made as ever.
- **Forms**: a form that posts is held with or without a button. A sign-in is one by its shape (one password that
  isn't a new one, little else to type), with a button and a heading that name no send.
- **Message boxes**: Enter in a field outside a form is held where the field says it is one (`enterkeyhint=send`,
  its name) or a button that sends stands in the box around it. A line break typed there is a new line
  (Shift+Enter), never the Enter that sends.

### Fields
One reading, for the guard on typing, for the values never read back, and for the challenge a page shows:
`autocomplete`; the field's names in the page's code (`billing_card_number`, `creditCardNumber`, `cvv2`, `otpCode`)
and in words, in several languages, each name read by itself (its class too, for what only such a field is called
there: `card-number`, `cvv`, a library's code boxes); its shape (a row of four to eight
one-character boxes, a placeholder of digit groups, `MM / YY`). `act.press` asks the guard for every key but the
ones that only move; a list that is a card's (its expiry month, by the page's own word) is guarded as its fields
are.

What the user typed into such a field is not in an agent's picture of the page either: `page.screenshot` draws it
as dots, as a password is drawn, in the page's own document and in its frames of other sites (a payment
provider's fields).

Nor is a card number read back from the request that carries it. In every frame of every page, a field's value
that is a card number by its digits (14 to 19 of them, the check digit right) is told to the browser when the
field is left or its form is sent, and once for what the page held when it loaded; from then on it is masked in
everything agents read of pages and of the traffic, as a typed password is. This asks nothing of the field's
name, so it holds for a card field that says nothing of itself and for one in a payment provider's frame. A number
of that shape the agent typed itself (a parcel's number) is its own and stays readable.

## Consequences
- A call that used to press as a side effect answers `not_actionable` (`would_send`) where the thing pressed is
  held; a request that isn't a read answers `needs_confirmation` once. Clients that drive the protocol directly pass
  `confirm` on `net.fetch`, `net.send` and `net.replay` as they do on `act.click`.
- More is held: a plain link named "Checkout" or "Share" as before, and now "Remove", "Sign out", "Donate". Headless,
  with `sends` on ask, a held step is refused; `sends=allow` lets an unattended session send.
- A row of one-character boxes is a code's, refused to agents unless `card-and-code-fields` allows it.

## Not decided here
- **Holding by effect**: stopping a press's first request that isn't a read, at the network, until it is confirmed.
  It needs no words. It needs to know what is noise first (beacons, queries sent as POST), measured on real sites.
- A form the page's own script sends with `submit()` raises no event and is not seen by the watch above; a button
  that says nothing of itself in words, code or place is not known.
- A card's security code and a one-time code are too short to mask by their digits: the request that carries one
  shows it to an agent that reads its pages' requests. A card number sent piece by piece as it is typed shows its
  first digits the same way.
- Opening an address that acts (`page.open` of `…/delete?id=3`) is not held; a site's policy (D-49) can refuse it.

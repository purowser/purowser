# D-65: Paw's models are the ones the provider lists

- Status: Decided (built)

## Context
Paw answers with a model of the user's: one in their ChatGPT plan, or one they pay for with a key. Which models there
are came from the agent library, as it was on the day of the build. So a new model waited for the next version, one that
was gone stayed in the menu, and a plan's or a key's own limits were not in it at all.

Two other places for the list were looked at. A file of our own would have to be kept up by somebody, could not know
what an account may use, and would have every Mac ask us something. A public catalogue knows prices and sizes, not
accounts, and is one more party that hears of the user.

Keys are the other half. One provider took a key; the others the user may already pay were missing.

## Decision
**The provider the user is with says which models there are. The agent library says how to talk to them.**

- The browser asks for the list, with the sign-in or the key it holds, at the provider that one belongs to and nowhere
  else. It takes a few facts of each model and keeps them in the profile. The panel's page is handed those facts; it
  still has no credential.
- It asks right after a sign-in or a new key, and when Paw is opened or used and the last list is more than six hours
  old. Somebody who never opens Paw has nothing asked for them.
- No answer, a refusal or an empty list changes nothing: the last list stays. Without one, the library's own is shown.
- What the library knows of a model is used as it is. A model it doesn't know is offered on the provider's description,
  at the providers where that was tried with real models. At the others it waits for a build that knows it.
- The model the user chose has left the list: Paw answers with the one the provider starts with. The choice is kept, in
  case the model comes back.

**A key can be given for OpenAI, Anthropic, Google and OpenRouter.** It is typed in the browser's bar, never in the panel,
and tried by asking for the list. What the provider says isn't a key isn't kept. Any other answer says nothing about the
key, and it is kept: a key may be allowed to answer and not to list.

**What the page can reach stays a table in the browser.** Each provider has its address, the paths that may be asked for
and the query each needs, the headers that travel, and the header its credential goes in. The page sends a stand-in
wherever its kind of request carries a credential; the browser checks it, takes it out, and puts the real one where the
provider wants it. The kind of credential is a field of the provider, so that none can fall through to another's. A
redirect is an answer, not a way: the credential never follows one.

Several providers can be set up at once. The conversation goes on with whichever is chosen, and each keeps the model and
effort the user chose there.

**A request allows an ordinary answer's length, not the longest the model can write**, at the two providers that go by
that number before there is an answer: OpenRouter refuses what could cost more than the credit left, and OpenAI counts it
towards the rate limit. At the two highest efforts the whole length stays, for the thinking. An answer that runs into the
limit says so in the panel; it never passes for a whole one.

## Consequences
- Signing in is there for ChatGPT only. The other providers' plans aren't offered: a key is what they give to programs.
- A model can be in the list and still fail in a conversation. Before a release every listed model of the ChatGPT plan is
  asked for one tool call, at every effort the menu offers.
- The list is as good as the provider's word. One that lists a model nobody can use in a chat puts it in the menu, unless
  its description says so (batch-only models are left out by their address).

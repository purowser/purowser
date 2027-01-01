# Security

## Report a problem
Please don't open a public issue for a security hole. Use
[Report a vulnerability](https://github.com/purowser/purowser/security/advisories/new) on this repository's Security
page: only the maintainers see it.

What helps:
- what an agent, a web page or another program could do that it shouldn't be able to;
- the steps, as small as you can make them, and the page or script they need;
- the version (**Purowser → About Purowser**) and the version of macOS.

Please leave out real passwords, cookies and keys. A made-up account shows the same.

## Which version is looked after
The newest release. Fixes go into the next one, and Purowser offers it to you inside the app.

## What counts
Anything that breaks one of the rules on [Security](https://purowser.com/docs/agents/security/). For example:
- an agent reads or acts on a tab that isn't its own, without your yes;
- an agent or a page gets a saved password, a card number or a one-time code;
- a step that sends, posts or buys goes out without the question it should have waited for;
- a web page reaches the browser's own pages or the socket agents use;
- a script leaves its sandbox;
- an update is taken that isn't signed as it should be.

The same page says what is out of Purowser's reach: a program that runs as your macOS user, outside a sandbox, can read
the profile's files.

A hole in WebKit itself is best reported to [Apple](https://security.apple.com) or to
[WebKit](https://webkit.org/security-policy/), who can fix it. If Purowser makes it worse, tell us too.

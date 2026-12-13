# D-53: Files sent to sites

- Status: Decided

An agent may use files in its own assets directory. Resolve symbolic links before checking that boundary.
For uploads and file pastes from outside that directory the browser shows the agent, receiving site and file
paths before sending. The sends setting applies. Ask is the default, allow is the user's standing consent
and refuse denies the transfer. When nobody can answer, an unanswered question denies the transfer.

The site policy still applies. The question uses the receiving frame's site where appropriate.
A change of destination during the question invalidates the answer.

# D-54: Who can use an agent name

- Status: Decided

Agent control accepts local clients through a Unix socket restricted to the account running the browser.
A process that can use the socket can present an unclaimed name. A bare name leaves it unclaimed.
The first client to supply a name with a secret claims that name in this profile. Later connections need
the same secret. The browser reserves its own assistant's name. Treat processes running as your user
as trusted, since they may also be able to read the client credentials.

The MCP server defaults to `mcp` and normally reuses a secret from the current user's application support
directory. Two independent clients using those defaults against the same browser profile share the same
agent identity, tabs and notes. Closing one connection does not end that identity. If the client cannot
store a secret, it tries the bare name, which cannot reconnect to a claimed identity.

Give each client a distinct `--agent` name for separate tab ownership. Use separate profiles to isolate
web sessions, as described in D-52.

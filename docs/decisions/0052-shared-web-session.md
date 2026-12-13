# D-52: The profile is the trust boundary

- Status: Decided

Tabs in one profile share a web session. A site can recognize the same signed-in account across tabs.
Tab ownership controls which tabs an agent operates. It cannot isolate cookies or site storage.
Use a separate profile for accounts or agents that need isolation.

Site policies and send approvals govern what an agent can do with that session. In windowed and headless
sessions an agent can inspect traffic attributed to its own pages and tabs currently lent to it.
Unattributed requests are private. Returning a borrowed tab ends the grant.

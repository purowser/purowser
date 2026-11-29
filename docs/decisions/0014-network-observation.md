# D-14: Network observation

- Status: Decided

## Context
Network observation. Options considered: delegate + resource timing / JS hooks / web process extension / Inspector (internal) / **embedded local proxy**.

## Decision
**Decided (2026-10-23): embedded proxy with a per-session CA**. Every profile's traffic always goes through its proxy; *decryption* is a separate switch, decided per new connection. **Amended 2026-10-25:** off by default everywhere, headless included. While on, the proxy's own TLS client talks to sites, and a compatibility survey found 10 of 79 sites broken or blocked that way. Agents read the HTTPS contents of their own tabs from the engine instead (`net.config` `contents`, D-40: on in headless sessions; in the GUI the user approves it). Decryption is turned on only to hold or change HTTPS requests (one click, or an agent's request the user approves). Without decryption the proxy tunnels as-is (the engine keeps its own certificate checks; host, timing and sizes are still recorded). Client-certificate hosts are never decrypted; bodies are recorded only when enabled (size-capped, redacted) (engine-level, sees every HTTP(S) request including service workers and beacons, supports interception, invisible to page JS, same design on Linux); JS / delegate signals only as fallbacks

## Source and evidence
Requirement (Burp / network-tab parity)

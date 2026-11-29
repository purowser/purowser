# D-40: Seeing the contents of hosts whose pages refuse the session certificate (HSTS preload and dynamic HSTS)

- Status: Decided

## Context
Seeing the contents of hosts whose pages refuse the session certificate (HSTS preload and dynamic HSTS). Options considered: keychain CA / engine SPI / Web Inspector network data / observe-mode hooks / page steps only.

## Decision
**Decided (2026-10-24):** **Linux:** the proxy allows each minted leaf with `allow_tls_certificate_for_host` when its `CONNECT` arrives (verified on github.com, wikipedia.org, x.com). **macOS:** no keychain CA (system-wide trust; the profile's CA key would read all traffic). For these hosts, contents come from WebKit's Web Inspector network data for agent tabs: bodies and request headers, which also feed the D-39 vault. This is internal only, never on agent-facing surfaces (principle 1), and Feasible per attached on demand only (≈ +190 MB per tab), not shown, console and debugger agents disabled. Fallback: observe-mode `fetch` / XHR hooks, only in agent tabs, only on the agent's request, never in the user's tabs. Until then, workflows on these hosts use page steps (`workflow.learn` says so). Data steps themselves work regardless: `net.send` is sent by the proxy, not by WebKit

## Source and evidence
Found: CFNetwork refuses the trust override on HSTS hosts

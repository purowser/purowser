# D-39: Secrets in traffic an agent sees

- Status: Decided

## Context
Secrets in traffic an agent sees. Options considered: redacted (`[redacted: N bytes]`) / value hash / slot placeholder resolved by the browser.

## Decision
**Decided (2026-10-24):** slot placeholders (`⟦pw:cookie:<site>:<name>⟧` …) that the browser resolves to the live value only in the same slot and site, in requests the proxy sends for the session; never in URLs, bodies, page text, scripts or stored workflows; otherwise the request is refused. The agent never sees the value

## Source and evidence
Security: values must not reach the model, its provider or a prompt injection; workflows still need to use the session

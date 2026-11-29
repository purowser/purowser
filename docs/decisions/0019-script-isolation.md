# D-19: Script isolation

- Status: Decided

## Context
Script isolation. Options considered: in-process / worker process + OS sandbox / WASM.

## Decision
**Decided (2026-10-24): worker process per run + OS sandbox** (macOS deny-by-default `sandbox_init`; Linux landlock + seccomp); it reaches the browser only through protocol messages on its pipe

## Source and evidence
QuickJS's past CVEs

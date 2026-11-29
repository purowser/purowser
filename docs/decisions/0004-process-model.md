# D-04: Process model

- Status: Decided

## Context
Process model. Options considered: single daemon / supervisor + per-session host.

## Decision
**Decided: supervisor + per-session host; daemon spawns hosts (`setsid`), flock registry, 30 s orphan timeout**

## Source and evidence
Prior art's single-process weakness

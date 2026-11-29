# D-26: Ref identity

- Status: Decided

## Context
Ref identity. Options considered: daemon-allocated integer + matcher / CSS selector / content hash.

## Decision
Allocated refs; matched by `(role, parent path, content hash)`; never reused; reset on top-level navigation

## Source and evidence
Prior art

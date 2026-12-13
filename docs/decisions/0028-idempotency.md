# D-28: Idempotency

- Status: Decided

## Context
Idempotency. Options considered: request id + TTL.

## Decision
An agent cannot reuse a request id for different parameters or a different method. The journal retains a completion
marker and digest for one day, committed with the action. A result can contain page or network data, so only the
in-memory cache holds it (512 recent entries, up to 64 KiB each). A retry returns a cached result when available.
After restart the browser reports that the action was already done and its result was not kept. It never repeats
the action to reconstruct a lost answer. Opening an older journal clears previously stored results (IT-247).

## Source and evidence
Prior art

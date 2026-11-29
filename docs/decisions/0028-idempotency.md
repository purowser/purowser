# D-28: Idempotency

- Status: Decided

## Context
Idempotency. Options considered: request id + TTL.

## Decision
`(agent, request_id)`: a repeated request returns the first result without acting; the same id for another request (method or params) is refused. Kept in memory (512) and, since 2026-10-31, a day in `journal.db`, committed with the action, so retries after a restart are safe too (IT-247)

## Source and evidence
Prior art

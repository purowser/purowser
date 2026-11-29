# D-38: Trust in a learned workflow

- Status: Open

## Context
Trust in a learned workflow. Options considered: run as-is / re-approve side effects.

## Decision
Proposed: a workflow runs with the rights of the agent running it, never more. Steps with outward effects (submit, post, buy, send, any state-changing replay) are marked when learned and need the same approval at run time as the original action. Secrets are never stored: workflows hold D-39 placeholders, resolved from the live session at run time

## Source and evidence
Principle 6, G2-07, D-39

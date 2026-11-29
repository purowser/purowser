# D-27: Concurrency safety

- Status: Decided

## Context
Concurrency safety. Options considered: state token / none.

## Decision
Every write may carry `expect_state`; stale writes are rejected with the current tree delta

## Refined 2026-11-15 (T2-ACT, PL-007)
The token was a hash of the whole semantic tree, boxes included, computed after every action: 10–60 ms per action on
a 5k-node page, and scrolling changed it. It now counts, as they happen, the changes that matter to an agent's next
action (an element that can be acted on, a heading or an alert came, went or changed; an attribute change around
one; a form value, the focus, the address; a frame loading) and reads them in well under a millisecond. Scrolling and
changes away from such elements no longer make a write stale. IT-276 checks what counts.

## Source and evidence
Prior art

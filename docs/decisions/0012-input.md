# D-12: Input

- Status: Decided

## Context
Input. Options considered: native events / JS `dispatchEvent`.

## Decision
Native by default; JS where native is unavailable, with `trusted:false` in the response. What is native, and at what pace, is D-44

## Source and evidence
—

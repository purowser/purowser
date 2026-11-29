# D-06: Wire format

- Status: Decided

## Context
Wire format. Options considered: JSON / line-based / msgpack.

## Decision
JSON; token cost reduced via deltas + byte budget + short fields; compact text rendering optional later

## Source and evidence
Deliberately different from prior art

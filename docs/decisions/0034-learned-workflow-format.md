# D-34: Learned workflow format

- Status: Decided

## Context
Learned workflow format. Options considered: journal export only / step list (JSON) compiled to a script / free script.

## Decision
Proposed: a typed step list (JSON, schema-validated) is the source of truth, with step kinds `act`, `data`, `wait`, `input`, `check`. It is compiled to a 2.9 script to run. Agents and humans can read, diff and edit it

## Source and evidence
The 2.9 "JSON plan → script compiler" becomes this compiler

# D-30: Is the GUI app an engine host

- Status: Decided

## Context
Is the GUI app an engine host. Options considered: headless hosts only / the GUI is a host too.

## Decision
The GUI app is also an engine host (the default "personal" session); the daemon connects to it. Agents open their own tabs in the user's running browser

## Source and evidence
Requirement

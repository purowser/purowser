# D-31: Agent keyboard isolation

- Status: Decided

## Context
Agent keyboard isolation. Options considered: none / `NSApplication.sendEvent:` filter.

## Decision
The `NSApplication` subclass drops keyboard events whose window number belongs to an agent window, so unhandled agent keys never reach the user's key window

## Source and evidence
A spike found the leak

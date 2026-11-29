# D-03: Linux engine

- Status: Decided

## Context
Linux engine. Options considered: WPE / WebKitGTK 6 + Xvfb / WebKitGTK + headless display.

## Decision
**Decided (2026-10-23):** WebKitGTK 6 with CPU rendering under a shared Xvfb (clicks in parallel, keyboard serialized per display), thin engine layer so WPE can be added later

## Source and evidence
Prior art's experience

# D-15: Session data store

- Status: Decided

## Context
Session data store. Options considered: native store / JSON export-import.

## Decision
**Decided (2026-10-23):** native store per profile (complete, durable across host crashes, deleted with the profile through WebKit's API); JSON blob only for portability

## Source and evidence
Prior art profile + lock

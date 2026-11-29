# D-08: Journal store

- Status: Decided

## Context
Journal store. Options considered: SQLite WAL / append-only file + index / redb.

## Decision
**Decided:** SQLite WAL (rusqlite), one file per session, dedicated writer thread, batches of 256 events / 50 ms; low-volume default events, `dom.*` opt-in with 100 ms coalescing, per-session size cap (256 MB) and age limit (7 days)

## Source and evidence
Prior art's mandatory audit

# D-35: Data source of a workflow step

- Status: Decided

## Context
Data source of a workflow step. Options considered: page only / network only / network first with page cross-check.

## Decision
Proposed: network first when finds a request whose response carries the data. The step keeps the page read as a fallback, and the first run of each version cross-checks a sample against the page

## Source and evidence
Requirement (2026-10-24): replay the request that returns the data (e.g. a profile's posts as JSON), found in history, never hardcoded

# D-36: Who decides inside a workflow

- Status: Decided

## Context
Who decides inside a workflow. Options considered: the browser calls a model / the caller decides.

## Decision
Proposed: the browser never calls a model. A step that needs a choice or free text pauses the run and asks the caller (`needs_input` with typed options). The caller answers with its own decider: a decision model for choices, an LLM for text

## Source and evidence
Keeps Purowser model-free. Trying it showed that a pick from a list needs a yes/no confirmation

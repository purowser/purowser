# D-05: Transport

- Status: Decided

## Context
Transport. Options considered: Unix socket JSON-RPC / gRPC / HTTP / line protocol.

## Decision
Local: Unix socket JSON-RPC 2.0. Remote: WebSocket + token

## Source and evidence
gRPC: tooling weight; line protocol: JSON requirement

# ADR-0035: Local inference runtime and model packages

- Status: Proposed. Not implemented.
- Date: 2026-12-04
- Context document: [M5 architecture](../M5-ARCHITECTURE.md)

## Context

Inference must work offline, CPU-only, without Python or a model server.

## Decision (proposed)

An `embed` interface behind which an in-process runtime is chosen in M5-C by measurement. Models are separate packages with a manifest (upstream revision, SHA-256, licence, space parameters). Install and change need user approval. Code-executing formats are refused.

## Alternatives

Mandatory Ollama or Python service; remote embedding API; compiling one model into the binary.

## Trade-offs

A native runtime adds build and supply-chain weight; the choice is open until measured.

## Verification

Network-disabled test; corrupted package refused; licence recorded for every package.

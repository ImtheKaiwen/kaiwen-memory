# ADR-0037: Hardware profiles and resource manager

- Status: Proposed. First slice implemented (pure decision functions, simulated hardware; see [report](../reports/M5-G-RESOURCE-MANAGER.md)); probing, scheduling integration and calibration are not.
- Date: 2026-12-04
- Context document: [M5 architecture](../M5-ARCHITECTURE.md)

## Context

Machines differ widely; silent model changes would corrupt results.

## Decision (proposed)

Profiles Lite, Balanced, Performance, Ultra are configuration, not paid tiers. A deterministic in-daemon component probes, recommends and schedules; it never downloads, applies a profile or changes an embedding space by itself. Under pressure it slows, pauses or falls back to lexical retrieval.

## Alternatives

A permanent monitoring service; automatic model switching.

## Trade-offs

Users must act to gain quality.

## Verification

Simulated-hardware tests give identical decisions; fallback is visible in results.

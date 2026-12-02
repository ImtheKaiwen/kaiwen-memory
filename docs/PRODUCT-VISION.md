# Product vision

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## Problem and users

Developers using multiple AI tools repeatedly lose project context, repeat decisions and inherit stale or unsupported claims. The primary user is an individual developer with local coding agents; secondary users are agent developers integrating a reusable memory API. The product is not an autonomous assistant or provider replacement.

## Value proposition

A portable, local memory authority with versioned knowledge, explicit evidence and dependency tracking, automatic capture, and a task-scoped context compiler. The user can correct the record without asking an AI, inspect what was delivered, and continue in another supported agent. The core never requires an LLM or a paid service. External agents may independently use cloud models.

## Differentiation hypothesis

Combining revision control with deterministic dependency invalidation and evidence-aware context compilation may reduce stale recall and make failures inspectable. These components have precedents; neither novelty nor superiority is claimed. Evaluate the combined behavior against simpler baselines and existing systems. Prioritize outcome metrics over feature count.

## Core user journeys

1. Install locally, preview and authorize an agent connection; verify it via doctor.
2. Work normally in agent A. Capture permitted events and checkpoint significant changes without a forced summary each turn.
3. Open agent B in the same project; retrieve a bounded current context and handoff, not the whole profile.
4. Correct a claim via CLI or UI. Inspect proposed diff, evidence and impact; commit the correction and mark affected dependent knowledge for review.
5. Inspect history, revert a change without erasing history, export a portable vault, or permanently erase private data under an explicit policy.

## Product boundaries

No continuous reasoning, autonomous tasks, arbitrary execution, hosted memory, device synchronization, required neural models, or universal interception of closed applications. Capture and injection are supported only when an authorized interface exists. No guarantee of perfect recall or factual accuracy.

## Success measures

Reduce repeated explanations, stale decisions and context tokens in controlled cross-agent tasks without sacrificing scope isolation. Preserve committed data under crashes, support lossless export/restore except explicitly erased material, and keep idle resource use low. See [TESTING-AND-BENCHMARKS](TESTING-AND-BENCHMARKS.md).

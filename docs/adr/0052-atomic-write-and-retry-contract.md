# ADR-0052: Atomic initial label, logical operation identity and redaction completion

> **Status:** Accepted as the architectural direction, subject to the corrections below (maintainer, 2026-12-09). Implementation: **A is accepted and implemented (PR #21, merge 6dcaba1) with the residual boundaries listed in its [report](../reports/M5-ATOMIC-LABEL-IMPLEMENTATION.md): other write paths, transport-credential lifetime and adapter-side consent are not rechecked at commit.** C: implementation design proposed in [M5-REDACTION-DURABILITY-DESIGN](../reports/M5-REDACTION-DURABILITY-DESIGN.md), not authorized. B: implemented in slices and completed in WP-05A ([report](../reports/M5-OPERATION-IDENTITY-WP05A.md), PR #66): technically accepted for internal experimental development (2026-12-13); the consent boundary below remains a production-readiness blocker. Order: A, then C, then B. All three must be resolved before production readiness. · **Date:** 2026-12-09
>
> Evidence: [M5-ATOMIC-WRITE-FINDINGS](../reports/M5-ATOMIC-WRITE-FINDINGS.md). The tests `atomic_label.rs`, `retry_identity.rs` and `redaction_completion.rs` of this ADR's PR are **characterisations of existing defects, not desired permanent behaviour**; each is replaced by a regression test of the corrected behaviour when its fix lands.

## Context and classification

Three findings of the writer reliability review ([M5-WRITER-RELIABILITY](../reports/M5-WRITER-RELIABILITY.md)) share one shape: a logical operation is split over several durable steps and an unknown outcome lands between them.

| Finding | Classification (maintainer) |
| --- | --- |
| **A4** a narrowing made between the record commit and the default-label commit is overwritten by the later, unconditional policy row (reproduced under a widened window) | **blocking authorization and privacy defect** |
| **B** a model retry reaches the daemon under a new idempotency key | **write-integrity and retry-identity defect** |
| **C6** redacted content returns when an older backup is restored with an explicit stale ledger copy while the live vault is unavailable | **blocking privacy defect for protected restoration and purge-safety claims**. It is demonstrated under that explicit operator action. It is **not** a failure of the current default CLI restore path, which fails closed. |

Other confirmed facts: A1 the default label is lost after an unknown outcome (towards less visibility); A3 a keyed replay after narrowing is answered `NotFound` to the author; C1 to C3 an expired-acknowledgement redaction commits, the ledger waits for the next start, and the retry answers `STALE_PLAN`. **No actual process termination was tested**: the "process stopped before the ledger write" state is simulated by the state the service leaves on return.

## Decision

### A. The initial label is decided inside the creation commit (authorized for implementation)

1. **Privacy ordering:** `local_only < trusted_agents < shareable` (`Privacy::rank`). An unknown, absent or unreadable value is `local_only`.
2. **Never above the authorized restriction.** The service computes a **cap** from the originating operation: `local_only` for a held conversation, a restricted conversation, text extracted from messages, or an explicit local-only restriction; `shareable` (that is, "up to the default") otherwise. The writer evaluates, inside the commit, `label = min(cap, the creator's default read in this transaction)`. A `local_only` result writes no row (as today).
3. **Policy-sensitive conditions are checked at the write boundary, and stale input fails closed.** The commit carries a `gate`: the revision of the rows the decision rested on (every provider and binding row, and the creator's own default). The service reads it **before** the decisions it guards; the writer recomputes it in the transaction and, if it differs, refuses with `POLICY_CHANGED` and writes nothing (the caller repeats the request under the same key; nothing was committed, so no canonical write can duplicate). The gate deliberately excludes record labels, so creations never invalidate one another. The writer also re-checks, in the same transaction, that the principal is **not revoked** (`PRINCIPAL_REVOKED`: `DisablePrincipal` keeps the grant rows), that it still holds the **write grant** (`AUTHORIZATION_CHANGED`) and, where the operation returns the record (`create_memory`), the **read grant** and a resolvable destination. Token expiry, rotation and adapter-side consent are deliberately not checked here; an accepted durable event is processed under the authority its submitter has now. See the implementation report for the precise boundary. This is not a general authorization rewrite. Binding and provider changes are covered by the gate.
4. **Consent** is an adapter-side authorization (per call, under the authorization lock, before dispatch); the daemon holds no consent state. It cannot be revalidated at the write boundary and remains the adapter's responsibility (finding B). **Extraction policy** is configuration read by the service; its outcome enters the commit as the cap, and the extraction guard still serializes the extraction lane with the commit.
5. **Paths:** `create_memory` (agent), event consolidation (`FinishEvent`), manual and balanced extraction (their candidate labels were already in the `FinishEvent` transaction and are unchanged), held candidates (cap `local_only`), batches (one commit; labels, records and the event state change together). The post-commit default-label write is **removed** from every path.
6. **Replay.** Idempotent replay is answered before any other check and writes nothing; it can never widen. A replayed record that is no longer visible to the caller is still answered **`NotFound`**. No other acknowledgement is introduced unless a separately reviewed response contract proves it discloses nothing.
7. **Existing records.** Records whose initial label was lost earlier stay `local_only`. **No automatic repair widens existing records.**
8. **Derived metadata.** The label row and the record are in one transaction; the existing triggers keep `current_state.privacy` equal to the ledger, so the index generation and the ledger cannot disagree (`vault::check` already detects a disagreement).

### B. A logical operation identity (design only; not authorized)

Three identifiers stay distinct: the **transport request id** (JSON-RPC `id`, per request), the **native tool-call id** (`claudecode/toolUseId`, `callId`; consumed once; authorization binding only, **never an idempotency key**) and the **logical operation id** (one intended write).

1. A response that carries a server-generated identifier cannot recover a lost response. The design therefore has three cases, kept apart:
   - **Caller-supplied identity established before dispatch:** an optional `operation_id` argument chosen by the caller before the first attempt and reused on every retry of that intent.
   - **Adapter-generated identity durably recorded before dispatch:** if the caller supplied none, the adapter generates one and persists it (journal, fsync) **before** sending, so a retry after a lost response or a restart can reuse it.
   - **Recovery of an unknown outcome when the response was lost:** by listing the pending operations of the conversation from the journal and re-sending with the recorded identity; never by inference.
2. **A journal cannot infer intent.** Two calls with identical payloads are two intentional writes unless the caller names the same `operation_id`. **No silent deduplication**, and a key is never derived from content alone.
3. **Scope and validation:** an identifier is validated (length, charset) and scoped by workspace, authenticated principal, conversation, **consent generation**, tool and relevant operation scope (project, batch). The daemon already scopes keys by workspace and principal and answers a different payload under the same key with `IDEMPOTENCY_MISMATCH`.
4. **Authorization is never bypassed on replay.** Every attempt, including a retry, presents a fresh native tool-call id, is bound and permission-checked like a new call, and only then uses the stored operation identity.
5. **A revoked or expired identity never becomes a fresh write.** After revocation or expiry a retry is refused; the caller must choose a new `operation_id` deliberately.
6. **Journal:** bounded entries and age; one file per conversation with exclusive creation and atomic replacement; safe under concurrent adapter processes; crash-safe (write, fsync, rename, directory sync where the platform supports it); discarded on revocation.
7. **Batches and events keep their semantics:** an event is deduplicated by its own `idempotency_key`; batch items derive item keys from the operation identity and index, so a partial success replays item-wise.
8. No automatic unkeyed retry is introduced.

#### Implementation status and authorized changes to part B (WP-05A, 2026-12-13)

The maintainer authorized a vault-side consent registry, canonical checkpoint identity and a CLI recovery. [Report](../reports/M5-OPERATION-IDENTITY-WP05A.md).

* **Consent (replaces A.4 and the limit in A.3 for MCP writes).** The vault issues and holds the consent generation; only a human workspace administrator changes it; the writer checks the claimed generation in the transaction of the write or replay, which runs alone. The adapter's files only withhold.
* **Scope (B.3).** Tool and operation id identify the operation within workspace and principal. Conversation, session and consent generation are recorded with it and must match; they are not part of the key, so a change of one refuses the attempt instead of making a new write.
* **Journal (B.6).** It is not discarded on revocation: that would forget identities. Every write is recorded, under a generated id if the caller named none. Recovery metadata expires, the protection of an identity does not.
* **Batches (B.7).** A batch is one operation and one event; consent is checked when it is accepted and again when it commits.
* **Namespace.** The adapter derives the identity from tool and caller `operation_id`: one caller id under two tools is two operations. The vault holds an identity to its tool; a claim naming another tool is a conflict.
* **Payload conflict.** A different canonical payload under a completed identity is `OPERATION_ID_CONFLICT`, also where the service refuses before the writer; a redacted digest is never compared or rebuilt.
* **Production blocker (open).** Consent is checked for the MCP operation contract only: an agent credential can write over plain HTTP without a claim, and hook capture rests on the adapter's files. The registry is therefore not an agent-write authorization boundary. Smallest correction proposed: the vault refuses every content write of an agent principal without a claim of a current generation, and hook events carry the claim their spool already stores; see the [report](../reports/M5-OPERATION-IDENTITY-WP05A.md#production-readiness-blocker-consent-is-not-a-universal-agent-write-boundary). Not implemented.
* **Repeat of a durable operation whose result is hidden (addition to A.6).** `OPERATION_ALREADY_COMMITTED`, to the caller that completed it under the same current consent, with no record, revision or reason. For requests outside the operation contract `NotFound` stays.

### C. Redaction durability and protected restoration (design only; not authorized)

Layers, kept apart in text, API and tests: **logical redaction** (committed row and replaced content), **derived-data cleanup** (vectors, segments: ADR-0045 purge obligations), **purge-ledger persistence** (`purge-ledger.json`), **physical compaction** (offline; application-level, **not forensic erasure**: file-system blocks, earlier backups and copies outside the vault are untouched).

1. **Preparation only after confirmation.** A `prepared` ledger entry (identifiers and spec only, no content) is written **only after** the exact redaction plan has been validated and the owner's confirmation token has been verified against the current records. An unconfirmed, stale (`STALE_PLAN`), invalid or rejected request never reaches the ledger, so it cannot become a redaction through a restore.
2. **Point of no return.** Once the `prepared` entry is durable (file synced, directory entry synced where supported) the redaction is **authorized and irrevocable**: restore and recovery treat it as intended and complete it. Before that point the request leaves no trace.
3. **Recovery:**

   | Situation | Behaviour |
   | --- | --- |
   | failure before preparation | nothing durable; the request may be repeated |
   | failure after durable preparation, before the database commit | the entry is `prepared` with no row: start-up completes it by re-validating the same spec and committing; a restore **applies** it (more redaction, which the owner confirmed) and reports it |
   | transaction rollback | as above; the entry stays `prepared` |
   | unknown commit outcome | the retry carries the same redaction request id, finds the stored row or the prepared entry, returns the stored report and runs the missing steps (never `STALE_PLAN` for a committed operation) |
   | failure while finalizing the ledger | the database row is authoritative; `finish_redactions` at every start rewrites the ledger from it |
   | process termination and restart | start-up reconciles `prepared` entries, the ledger and the log before accepting writes |
   | concurrent redactions and restoration | serialized by one lock order (below) |

4. **Lock order** (fixed and documented in code): daemon ownership lock, then `purge-ledger.lock`, then the database write lock. Restore takes the ledger lock only to read the copy it applies; it never takes the database write lock of a live vault. The existing ledger locking is preserved.
5. **Durability:** atomic replacement (write a temporary file, fsync, rename), directory fsync where the platform allows it, and the stated limits where it does not (some Windows file systems, network and synced folders give no directory-entry durability guarantee).
6. **A sequence number or a receipt does not prove freshness** without an authoritative current reference (the live vault). It can show that one copy is older than another copy of the same vault, or historical coverage, nothing more (DEC-C-01).
7. **Protected restoration is fail-closed.** When the live vault **and** any authoritative freshness reference are unavailable, an unverifiable ledger is **rejected** by the protected restore path. The explicit stale-ledger acceptance of today is removed from the protected path.
8. **Unprotected recovery is a separate, named workflow**, never reported as purge-safe (`purge_safety: "unprotected"`), not combinable with a ledger argument, and reviewed before it is implemented.
9. **Every restore entry point is reviewed, the library included:** `restore_vault` (applies no ledger at all), `restore_with_ledger`, `ledger_for_restore`, the CLI `restore`, managed-backup listing (`predates_redaction`) and the daemon if it ever restores. The library's unprotected entry point is renamed or gated so that an unprotected restore cannot be reached by accident.
10. **Schema:** the current schema version is **13**; a new migration, if one is needed, is version **14** (the next available), upgrade only (nullable completion columns on `redactions`). The ledger format moves to `/2`; readers accept `/1` and treat it as unverifiable under the new rule.
11. No forensic deletion is claimed.

#### Maintainer decisions on part C (2026-12-10)

* **DEC-C-01 Receipt freshness (approved with corrections).** A hash-chain receipt is a verified historical lower bound, not proof of current freshness: an old receipt and an equally old ledger agree while omitting later redactions. Protected restoration requires an authoritative current reference (C-1: the live vault); a receipt may show chain integrity and historical coverage but never authorizes a protected restore and is never reported as current purge safety. No external service or cloud dependency. The ledger is an **append-only** hash chain (canonical encoding, consecutive sequence, finalization as an appended transition, hashes compared only for equality and chain membership); `vault_id` equality alone does not make a source authoritative (restored vaults diverge); all known redactions survive upgrade and reconciliation; restore uses a consistent snapshot of reference and ledger, reports the exact point through which protection was verified, and reserves its target atomically.
* **DEC-C-02 Pending redaction (approved).** After durable preparation completion is obligatory; a later commit failure does not cancel it; stable identity and idempotent completion; unknown acknowledgement outcomes are kept distinct from confirmed pending completion; an uncertain operation is never reported as definitely rolled back.
* **DEC-C-03 Windows durability (approved with conditions).** Dependency-free; `file_synced` is reported where directory-entry durability cannot be established; no power-loss claim from file synchronization alone; a prepared entry may be lost after power failure while the database commit survives; an error after rename is not classified as "nothing durable"; fail closed when authoritative redaction evidence cannot be reconciled. Full cross-platform power-loss durability is an explicit **pre-release requirement**.
* **DEC-C-04 Migration 14 (approved for C-2).** Explicit completion audit columns; existing checksums, immutable history, transactional upgrades and older-binary refusal preserved; the original report is reconstructed from the stored spec and targets. Not part of C-1.
* **Staging.** C-1 (protected restoration) is authorized; C-2 and B are not. Design: [M5-REDACTION-DURABILITY-DESIGN](../reports/M5-REDACTION-DURABILITY-DESIGN.md).

## Alternatives

- **A:** keep two commits plus a compare-and-set label (leaves the loss window); apply the default on replay (rejected: can widen); a precondition on the whole workspace revision (rejected: every label write would invalidate every concurrent creation); the label inside the record body (changes the revision model).
- **B:** derive the key from content (merges intentional writes, rejected); use the native call id as the key (a retry has a new id); an adapter retry loop (duplicates a canonical write when the first commit lands late, rejected); an identifier returned only in the response (does not cover a lost response).
- **C:** the ledger inside the database transaction only (the file is outside the database and the live vault may be gone); a sequence number as freshness (no trusted reference); a mandatory second ledger copy outside the vault (useful, a deployment decision, future work).

## Trade-offs

A adds two indexed reads and a grant read to the creation transaction and one possible `POLICY_CHANGED` repeat when policy changes concurrently. B adds a small journal and an optional argument. C adds an fsync before every redaction commit and removes a convenience of restore. No dependency, mandatory service or telemetry is added; no durability setting is weakened.

## Backward compatibility and migration

- **A:** no schema change (labels are existing policy rows). `CommitRequest` gains an optional field (`serde(default)`); old commits and operation rows replay as before. `InboxReads` gains one method. A new `POLICY_CHANGED` / `AUTHORIZATION_CHANGED` refusal exists for agent creations; the caller repeats the request under the same key.
- **B:** `operation_id` is optional; old `mcp-` keys keep working.
- **C:** migration 14 (the next available) and ledger `/2`, upgrade only.

## Privacy and durability analysis

A narrowing is never overwritten by a default; a replay never widens; lost labels are never repaired upward. The cap and default are enforced where the write happens. C6 is a demonstrated resurrection under an explicit stale-ledger restore with the live vault unavailable; it blocks any purge-safety claim until C is implemented.

## Verification plan

**A (regression tests replace the characterisation):** every privacy level; label and record roll back together; unknown acknowledgement then keyed retry; owner narrowing concurrent with creation; default, grant, binding and provider changes (stale gate fails closed); held and local-only restrictions beat permissive defaults; event and batch atomicity with fault injection; replay after narrowing (`NotFound`); no visibility through lexical or dense retrieval; eligibility metadata and vault integrity checks. **B and C** as in the findings report, each with negative cases; C adds the restore matrix, a fault between the prepared entry and the commit, and a migration test.

## Implementation scope

1. **A** (authorized): canonical creation transaction, initial-label selection and enforcement, agent default label, event consolidation and `FinishEvent`, manual and balanced extraction, held candidates and local-only restrictions, batches, effective privacy metadata, policy-sensitive validation, replay. 2. **C** (not yet authorized). 3. **B** (not yet authorized). Separate PRs, in this order.

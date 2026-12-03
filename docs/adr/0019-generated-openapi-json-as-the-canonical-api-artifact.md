# ADR-0019: Generated OpenAPI JSON is the canonical published API artifact

> **Status:** Accepted (maintainer, M1 review, 2026-12-03) · Verification: drift test in CI

## Status

Accepted. The maintainer accepted the generated-OpenAPI approach conditionally: drift detection must stay enforced and there must be exactly one authoritative contract source.

## Context

The early design (DEVELOPMENT.md) suggested a hand-maintained `contracts/openapi.yaml`. M1 needed a contract that cannot silently diverge from the implementation, with Rust as the language of the domain, protocol and daemon.

## Decision

1. **The Rust types in `memory-protocol` are the single authoritative source**: request/response DTOs (serde), the route table with parameters, security and error responses (`utoipa` annotations in `openapi.rs`).
2. **`contracts/openapi.json` is a GENERATED, checked-in artifact** (OpenAPI 3.1, produced by `cargo run -p memory-protocol --bin gen-openapi`). It is the published contract; nobody edits it by hand.
3. **Drift is a test failure**, not a convention: `checked_in_openapi_contract_matches_the_code` compares the file with the freshly generated document (line endings normalised) and runs in `cargo test --workspace`, hence in CI; `gen-openapi --check` does the same from a script. A second test asserts that every route, the bearer security scheme and the error schema are present.
4. The daemon's router and the contract are two separate lists of routes. The daemon tests exercise every route (including 401/403/404/405 behaviour) so a route missing from either side is caught by a failing test, not by review. (Deriving the router from the contract was considered and rejected for now: it would couple the transport to the documentation framework.)
5. JSON, not YAML: the generator emits JSON natively, JSON diffs are stable, and no second serialiser is needed. A YAML rendering can be derived later without changing the source of truth.
6. No SDK is generated in this phase.

## Alternatives considered

- Hand-written `openapi.yaml` plus tests: two sources of truth, drift found late.
- Contract-first code generation (server stubs from YAML): heavy generator toolchain, awkward fit for the existing service layer, and still needs a drift check for the hand-written parts.
- No published contract: rejected, clients and adapters need one.

## Consequences

- Adding or changing an endpoint = change the Rust DTO/annotation, run `gen-openapi`, commit the artifact; CI fails otherwise.
- `utoipa` (build-time derive macros, `utoipa-gen`) is a production dependency of `memory-protocol` only; no other crate depends on it. It does not run at request time except to render the document in tests/tooling.
- Compatibility review of a contract change stays a human step (the diff of `openapi.json` is the review artifact).

## Reversal

Switch to contract-first generation only if a client SDK programme needs stronger guarantees than the drift test gives, and only with one source of truth retained.

# M6 product and distribution execution plan (WP-06A)

> **Status:** planning document, **accepted by the maintainer for continued internal development** (WP-06A, 2026-12-14; architecture and planning direction accepted, implementation not authorized by this document). Documentation only: nothing below is implemented, installed, scaffolded, transferred or published. It subdivides the existing M6 roadmap entry (web UI, Tauri, SDKs, Antigravity, Git evidence hooks; R-23 to R-25) and prepares M7; it replaces neither. Versions and licences of third-party projects were **observed** on 2026-12-14 from their GitHub and npm metadata; they are not pins and nothing was downloaded.

**Labels used throughout.** **[Approved]** a maintainer decision (2026-12-10 M6 direction, 2026-12-14 WP-06A package). **[Proposed]** an implementation detail this plan suggests; it needs review. **[Exists]** implemented and merged on `main`. **[Not implemented]**. **[Experimental]** implemented, internal, not exposed. **[Blocker]** a production gate. **[Decision]** a separate maintainer decision still required (register in §18).

## 1. Baseline

`main` = `907ccb834c5af4e24aa0be7a1d484ed4aa587384` (merge of PR #67, WP-05B), post-merge CI run 49350251197 green on Ubuntu, macOS, Windows and docs. WP-01 to WP-05B are closed and technically accepted for internal experimental development; schema at migration 20; 960 tests passed, 0 failed, 15 ignored (local, Windows). **No production acceptance, no release, no tag, no package.** Repository `ImtheKaiwen/kaiwen-memory`, public, Apache-2.0.

## 2. Decisions recorded

| # | Decision | Status |
| --- | --- | --- |
| A1 | Product = three layers: canonical memory engine; developer integration platform (HTTP, MCP, CLI, SDKs, hooks, skills); human-facing management applications (Desktop, local Web). Not an autonomous agent, hosted service, chat application or model. Works without paid service, cloud or mandatory inference model (R-01, ADR-0004). | [Approved] |
| A2 | Rust is the single canonical implementation of storage, application services, authorization, memory semantics, version control, retrieval and privacy. It is never reimplemented in another language. | [Approved] |
| A3 | SDKs are typed clients of canonical, versioned service contracts; OpenAPI (generated, ADR-0019) is the source of truth for HTTP. | [Approved] |
| A4 | SDK waves: (1) Python, TypeScript/JavaScript; (2) Rust client, Go, C#/.NET, Java/JVM; (3) optional, not a commitment: Kotlin, Swift, Dart, PHP, Ruby. No empty SDK projects. | [Approved] |
| A5 | Frontend: React, TypeScript, Vite, shadcn/ui, Tailwind CSS, Tauri v2 (Desktop), pnpm workspace. Desktop and Web share one React application, feature modules and design system; platform adapters for native/browser capabilities. | [Approved] |
| A6 | shadcn/ui is the single canonical visual and component standard; no competing general-purpose design system; one shared UI package; six layers (tokens, primitives, composites, domain components, feature modules, application shell). | [Approved] |
| A7 | English (source) and Turkish; light/dark/system themes; command palette; keyboard-first; WCAG 2.2 AA as an engineering target (not a certification); offline; explicit daemon-unavailable state. | [Approved] |
| A8 | Monorepo preserved; intended future home `kaiwen-technologies/kaiwen-memory`; transfer only in WP-06B with separate authorization. | [Approved] |
| A9 | Provisional release progression v0.1.x Developer Alpha → v0.2.x Product Alpha → v0.3.x Product Beta → v1.0.0 RCs → v1.0.0 Stable. Exact versions, names, registries and any publication are separate decisions. Apache-2.0 and attribution preserved. | [Approved] (progression); [Decision] (details) |
| A10 | WP-06A to WP-06M subdivision of M6 (§15), plus proposed slots WP-06N (Antigravity) and WP-06O (Git evidence hooks). | [Approved] as proposed sequence; each package needs its own authorization |

## 3. Actual component inventory [Exists]

| Component | Kind | What it is today |
| --- | --- | --- |
| `memory-core` | library crate | domain model, application service (`MemoryService`), version engine, dependency engine, context compiler, merge, consent/operations, resources |
| `memory-storage` | library crate | SQLite vault (migrations 1–20), FTS5, eligibility, vectors and segments, purge ledger, lineage/anchor, backup/restore, branches |
| `memory-protocol` | library crate + bin `gen-openapi` | HTTP DTOs and the generator of `contracts/openapi.json` (OpenAPI 3.1, 77 operations, 127 schemas, `bearer` scheme) |
| `memory-daemon` | library crate | own HTTP/1.1 transport (ADR-0020): `127.0.0.1` only, bearer token on every route but `GET /v1/health`, **any request with an `Origin` header or a foreign `Host` is refused, no CORS ever** |
| `memory-cli` | bin `kaiwen-memory` | CLI, daemon lifecycle (`start/stop/serve/status/doctor`), owner/offline commands, `mcp-serve` and `agent-hook` entry points |
| `memory-agent` | library crate | MCP stdio server (tools `memory_status`, `memory_recall`, `memory_get`, `memory_history`, `memory_context`, `memory_remember`, `memory_update`, `memory_link`, `memory_checkpoint`, `memory_batch`), Claude Code/Codex hooks, installer, consent, operation journal |
| `memory-inference` | library crate (+ optional `candle` feature), bin `kaiwen_model` | local embedding runtime and offline model packaging (no model in the repository) |
| `spikes/*` | three crates | M0 validation spikes (not product) |
| `skills/` | 4 canonical skills | `kaiwen-memory`, `-doctor`, `-import`, `-setup` (ADR-0016) |
| `contracts/openapi.json` | generated artifact | drift-checked by a test |
| CI | `.github/workflows/ci.yml`, `diag-windows.yml` (manual) | fmt, clippy, tests, candle tests, rustdoc (Ubuntu), doc links; third-party actions pinned by SHA |

Workspace: Rust edition 2024, `rust-version = 1.99`, **`publish = false` for every crate**, `unsafe_code = "deny"`. No SDK, frontend, installer, package or release exists on `main` (baseline at the time of writing). *Correction 2026-12-16:* WP-06C to WP-06H are implemented on candidate branches (PRs #72 to #77) and none is merged into `main`; see CURRENT-STATE for the status vocabulary (implemented on a candidate branch, merged, internally accepted, experimentally distributable, production accepted). Nothing above is a public package: whether a crate is ever published is a decision per crate (§13).

## 4. API feature-exposure matrix and gaps

| Capability | HTTP `/v1` [Exists] | CLI only [Exists] | Internal service only [Experimental] | Deferred / [Not implemented] |
| --- | --- | --- | --- | --- |
| Health, identity, status | `health`, `me`, `status` | `doctor`, `resources` | | streaming status/events |
| Workspaces, projects | list/create | | | rename, delete |
| Memories | list (keyset `cursor`/`limit` ≤ 200), create, get, update (`expected_revision` mandatory, `Idempotency-Key`), archive, revert, history, search (lexical) | | dense and hybrid search, rank fusion | public dense/hybrid (needs end-to-end deadline, v2 evaluation) |
| Version control | commits, show, diff, revert, blame, revision diff, tags | | as-of graph, historical validity, historical lexical search (M5-H) | historical retrieval exposure (blocked: hard caps count hidden records) |
| Branches and merge | — | — | branch writes/reads, three-way merge, conflict inbox, cherry-pick, bisect (M5-I) | any API surface (ADR-0054 Proposed) |
| Evidence, relations, dependencies | evidence add/list/verify, relations add/list/remove, impact (read-only preview), revalidate | | | graph query endpoint (bounded neighbourhood) |
| Events, capture, candidates | submit, list, get, process, resolve, capture, candidates list/decide | | | |
| Sessions, checkpoints, handoff | sessions CRUD-like, purge, reset-context, resume; checkpoints; handoff | | | |
| Context compiler | compile (with `base_context_id` delta, `include_historical`), receipt, delivery, replay | | hybrid compile (M5-F) | |
| Sharing firewall | get, defaults, bindings, providers, per-memory labels | | | |
| Consent and operations | consents list/grant/revoke, `operation_status` | `consent operations`, `consent recover` | | universal agent-write consent [Blocker] |
| Privacy | redactions (plan/confirm), session purge | | | permanent erase across backups |
| Principals, tokens | create, revoke, expiry, rotate-token, grants | `token reset-owner` (offline) | | short-lived UI session credentials |
| Backup, restore, lineage | `backup` | `backups list/delete`, `restore` (protected), `ledger *`, `lineage *` | | restore over HTTP (needs a reviewed owner channel) |
| Indexing, spaces | status, pause, resume, spaces list/create/activate | `reindex`, `compact`, `index create-space` with a package | resource manager decisions | model install over HTTP (never automatic) |
| Daemon lifecycle | `shutdown` (admin) | `init`, `start`, `stop`, `serve` | | supervisor/service install (needs approval, ARCHITECTURE "no background service without approval") |
| Agent integrations | — | `connect/disconnect`, `integration doctor/rotate/package` | | discovery + permission preview API for onboarding |

**WP-06C outcome (2026-12-15, draft PR):** G6 audited (seven list endpoints have no pagination; additive pagination proposed), G7 and G8 done (generated `contracts/api-catalogue.json`: error codes with status, retry rule and surface; version identities; `kaiwen-memory version`), G1/G2 designed in [ADR-0055](adr/0055-ui-transport-and-authentication-boundary.md) (Proposed), G3/G4/G5/G9 deferred, G10 confirmed not exposed ([report](reports/M6-WP06C-API-FOUNDATION.md)).

**API gaps that block planned features** (each is a WP-06C design item, not an approval to expose):

1. **G1 – Browser/webview access.** The daemon refuses every request carrying `Origin` and emits no CORS. A browser page and a Tauri webview (which sends an origin) therefore cannot call it. Proposed: Desktop calls the daemon from the Tauri Rust side only (§6.4); local Web uses a same-origin design served by the daemon itself with a cookie-bound, CSRF-protected UI session (§6.5). Needs an ADR (transport and authentication change) and a security review.
2. **G2 – UI credentials.** Today every caller holds a long-lived bearer token from a file. The UI must not embed or persist it in browser storage. Needs short-lived, scoped UI sessions issued by the daemon (ADR).
3. **G3 – Change notification.** No event stream; the UI can only poll. Proposed: bounded polling with ETag/sequence first; a server-sent event stream only after a transport review.
4. **G4 – Owner operations over HTTP.** Restore, lineage, ledger, connect/disconnect, consent recovery and token reset are CLI-only by design (daemon stopped, ownership lock). The UI shows them as guided CLI steps or invokes them through a reviewed Desktop-only native command; never through a generic shell.
5. **G5 – Integration discovery and permission preview** for onboarding do not exist as an API.
6. **G6 – Pagination coverage.** Keyset pagination exists for memories, commits and search; other list endpoints must be audited for bounds before a table UI binds to them.
7. **G7 – Error contract.** `ErrorDetail.code` documents 12 generic codes, while the service also returns domain codes (`STALE_PLAN`, `LINEAGE_DIVERGED`, `CONSENT_NOT_CURRENT`, …). A closed, versioned error-code catalogue is needed for SDK error mapping and UI messages.
8. **G8 – Compatibility negotiation.** `health` returns `api_version` and `schema_version`; a documented compatibility range (client ↔ daemon) is needed.
9. **G9 – Graph and impact views.** Bounded neighbourhood queries (depth, node and edge caps, hidden-record-safe counts) are needed before any graph UI.
10. **G10 – Branch/merge, historical and dense/hybrid surfaces** stay internal until their own gates (ADR-0054 review, hidden-row caps, end-to-end deadline, v2 evaluation) are met.

## 5. SDK architecture [Proposed]

**WP-06C:** retry and idempotency are now recorded per operation in the generated catalogue (10 operations honour `Idempotency-Key`, `submit_events` is deduplicated by each event's own idempotency key, 34 are never retried automatically); shared conformance cases exist in `contracts/conformance/`. Proposed generators: openapi-python-client (Python) and openapi-typescript + openapi-fetch (TypeScript), pending approval of the acquisition request ([report §06C.3](reports/M6-WP06C-API-FOUNDATION.md#06c3-sdk-generation-and-tooling-evaluation-only-nothing-installed)).

**Layers.** (1) *Transport and schema layer* generated from `contracts/openapi.json` at a pinned contract version, never edited by hand (DEVELOPMENT "never manually patch generated SDKs"). (2) *Idiomatic public layer* written by hand: resource-oriented clients (`client.memories.update(...)`), typed results, no generated names leaking into the public API. Only operations marked stable in the contract are exposed; experimental, owner-offline and internal capabilities are not (§4).

| Concern | Contract |
| --- | --- |
| Authentication | bearer token read from a file path or environment (`KAIWEN_MEMORY_TOKEN`), never logged, never in URLs; optional OS keychain later. No token discovery by scanning. Loopback only by default; a non-loopback base URL is refused unless explicitly allowed. |
| Sync/async | Python: sync and async clients over one transport implementation. TypeScript: promise-based; Node 20+ and browsers only through the same-origin channel of §6.5. |
| Errors | one base error type; subclasses per catalogue code (G7): `Conflict` carries `current_revision`, `Blocked` carries code and items, `RateLimited` retry hint, `DaemonUnavailable` distinct from `NotFound`. Unknown codes map to a generic error that keeps the code. |
| Timeouts and cancellation | per-call timeout with a default; cancellation (Python `asyncio` cancellation, TS `AbortSignal`). Cancellation never implies the server did not commit: the outcome is unknown and the idempotency key resolves it. |
| Idempotency and retry | **verified per operation, never assumed** (maintainer, 2026-12-14): the contract (WP-06C) marks for every mutation whether the server honours `Idempotency-Key` and whether a repeat is safe; only operations so marked and covered by a conformance test are retried automatically, always with the same key, only after transport failures, `TIMEOUT`, `QUEUE_FULL` or 429, with bounded attempts and jitter. Every other mutation (e.g. two-step plan/confirm redaction, checkpoints until their idempotency slice exists, owner operations) surfaces an unknown outcome to the caller instead of retrying. Never retried: `CONFLICT`, `FORBIDDEN`, `INVALID_ARGUMENT`. |
| Expected revision | required argument on update/archive/revert; a conflict raises with the current revision; no automatic "fetch latest and overwrite". |
| Pagination | async/sync iterators over `next_cursor`; page size bounded by the server limit; no "fetch all" helper without an explicit maximum. |
| Compatibility | the SDK declares a supported API range and checks `health.api_version` once; mismatch raises a clear error. SemVer per SDK; contract version recorded in the package metadata. |
| Conformance | shared, language-neutral fixtures (request/response pairs, error cases, pagination, idempotent retry, conflict) under `contracts/conformance/`, run by every SDK against a real local daemon started from the same commit with a synthetic vault. |
| Dependencies | minimal runtime dependencies; licences permissive and recorded; lockfiles for development; no telemetry. Candidates (not approved): Python `httpx` (BSD-3-Clause) and `pydantic` v2 (MIT); TypeScript built-in `fetch` plus generated types (`openapi-typescript` MIT, or `@hey-api/openapi-ts` MIT). Generator choice is a [Decision] in WP-06C. |

Later waves (Rust client, Go, C#/.NET, Java/JVM) follow the same two-layer contract and the same conformance suite; the Rust client is an HTTP client, distinct from the in-process crates (ADR "embedded mode only with exclusive vault ownership").

## 6. Shared frontend architecture [Proposed]

### 6.1 Packages (pnpm workspace)

| Package | Responsibility |
| --- | --- |
| `apps/desktop` | Tauri v2 entry point: window, native adapter, Rust commands (daemon connection, credential custody, file dialogs) |
| `apps/web` | Vite entry point of the local Web build and its browser adapter |
| `packages/app` | the shared React application: routes, shell, feature modules, application state; platform-agnostic |
| `packages/ui` | the one shared UI package: tokens, shadcn/ui primitives and composites, domain components |
| `packages/api-client` | typed client from the canonical OpenAPI (same generated layer as the TypeScript SDK, plus UI query hooks) |
| `packages/i18n` | translation catalogues (en source, tr), formatters |
| `packages/platform` | the platform-adapter interface and test double; implementations live in the two apps |
| `packages/config` | shared TypeScript, lint and test configuration |

Feature modules live inside `packages/app` (`features/<name>`) until a boundary justifies a package (ARCHITECTURE "grow on demand").

### 6.2 Platform adapter interface

Capabilities behind one interface: daemon connection and status, credential acquisition (never exposing the token to JavaScript on Desktop), file open/save dialogs, opening external links, clipboard, OS theme and locale, notifications, application version. Browser implementation: same-origin fetch, browser file APIs, `matchMedia`. Native implementation: Tauri commands with a capability allow-list. Feature modules depend on the interface only.

### 6.3 Data and state

TanStack Query for server state (cancelable requests, bounded caches, explicit invalidation after commit acknowledgement); a small client store (Zustand candidate) only for UI state; React Router for routes; drafts stored locally per record (IndexedDB on Web, application data on Desktop) and never treated as canonical.

**Cache and draft invalidation (maintainer, 2026-12-14).** Server-state caches are discarded, not refreshed in place, on: a redaction or session purge (every cached record, search page, receipt and diff of the affected workspace); a revocation or narrowing of the caller's authorization or consent; a credential change (rotation, revocation, expiry, new UI session); a workspace switch or removal; a vault replacement (restore, adoption, a different `vault_id`/`lineage_id`/`instance_id` reported by the daemon). Drafts are bound to (vault, lineage, workspace, principal, record, base revision): a draft whose binding no longer holds is not shown as editable; a draft whose record was redacted is deleted with the redaction. **Persistent drafts are not enabled until a privacy and retention contract exists** (what is stored, encryption at rest or not, maximum age, deletion on redaction, logout and vault replacement, exclusion from backups and diagnostics); until then drafts live in memory for the session only. [Decision D-15]

### 6.4 Desktop runtime (Tauri v2)

* One canonical local daemon and vault. The app **connects** to a running daemon; it may **start** one (`kaiwen-memory start`) only after explicit user consent, and never installs a background service without approval.
* Closing a window never stops an independently running daemon; a daemon the app started is stopped only on explicit request.
* All daemon calls go through Rust commands in the Tauri process: the bearer token is read there and never handed to the webview (G1/G2). Minimal capabilities: no shell plugin, no arbitrary command execution, no remote URLs, filesystem scoped to user-chosen files.
* Strict CSP (no remote scripts, styles or fonts; no `unsafe-eval`), no untrusted HTML rendering, bundled assets only.
* Reconnection with backoff; compatibility check via `health`; supervision limited to reporting the daemon state (unavailable is never shown as an empty vault).

### 6.5 Local Web runtime

* Initial Web product = local management interface on the same machine; no public exposure, no remote multi-user hosting, no device synchronization.
* Proposed same-origin delivery: the daemon serves the built static assets under a UI path on its loopback port, and authenticates the browser with a short-lived, HttpOnly, SameSite=Strict session cookie obtained through an owner-initiated pairing (e.g. a one-time link printed by the CLI), with CSRF tokens on mutations, strict `Host` validation (DNS rebinding) and an exact `Origin` match for the UI path only. The existing "no `Origin`, no CORS" rule stays for the API used by agents. **Requires an ADR and an independent security review before implementation** (G1, G2).
* No long-lived bearer token in frontend code, `localStorage`, `sessionStorage` or IndexedDB.

## 7. UI design system [Proposed]

* **Primitive foundation.** shadcn/ui offers several primitive bases (registry `bases.ts`: Base UI, Radix UI, React Aria, UI SDK). Since 2026-07-02 **Base UI is the shadcn/ui default**; Radix remains fully supported. **Base UI is the preferred foundation** (maintainer, 2026-12-14; `@base-ui/react` 1.9.0 observed, MIT), subject to compatibility and accessibility verification in the frontend foundation work (WP-06F/06G); Radix (`radix-ui` 1.8.4, MIT) is the fallback if that verification fails. Mixing bases is forbidden. [D-02: preference recorded; confirmation after verification]
* **Layers.** (1) tokens: CSS variables for colour (light/dark), radius, spacing, typography, motion, z-index, focus ring, status colours paired with icon and text; (2) primitives: shadcn components copied by the shadcn CLI into `packages/ui`, unmodified where possible; (3) composites: data table, command palette, empty/error state, confirmation dialog, diff view, form field; (4) domain components: memory card, revision badge, validity badge, evidence chip, receipt viewer, consent indicator, daemon status; (5) feature modules; (6) application shell (sidebar, header, command palette, toasts).
* **Rules.** Compose existing primitives; shared tokens only (no hard-coded colours, spacing or typography); light and dark; keyboard-operable with visible focus; no colour-only status; every component independently testable; no user-facing strings inside reusable components (props or i18n keys). Install only the components a package needs.
* **Icons.** Lucide (`lucide-react` 1.91.0 observed, ISC) is the shadcn default icon set.
* **Isolated development.** Storybook (MIT, 11.x observed) or Ladle (MIT, last release 2025-11) optional; decide in WP-06G on maintenance cost. [Decision D-06]

## 8. Cross-cutting UI requirements [Approved; implementation Proposed]

* **i18n:** English source catalogue, complete Turkish; one library: **`i18next` + `react-i18next` (MIT) are the preferred candidates** (maintainer, 2026-12-14) — not an approved installation; FormatJS `react-intl` (BSD-3-Clause) and Lingui (MIT) remain alternatives [D-03: preference recorded; installation decided in WP-06H]; ICU plural/select; `Intl` for dates, numbers, durations, relative time; error codes mapped to translated messages (G7); pseudo-locale and missing-key checks in CI.
* **Theming:** light, dark, system; one theme provider; tokens only.
* **Navigation:** route table shared by Desktop and Web; one keyboard-shortcut registry; command palette (`cmdk`-based shadcn Command) on Ctrl/Cmd+K; accessible labels.
* **Large data:** server pagination with cursors where the API offers them (G6), TanStack Virtual for long lists, TanStack Table for tables, lazy evidence content, cancelable requests, bounded graph expansion, nothing vault-wide loaded at startup.
* **Accessibility:** WCAG 2.2 AA engineering target; automated checks (axe-core, MPL-2.0, test-only) plus manual keyboard and screen-reader passes; every graph view has a list/table alternative.
* **Offline:** no external fonts, scripts, telemetry or CDNs; daemon unavailability is an explicit state.
* **Standard states:** loading, empty, error, permission denied, conflict, partial results, stale index, indexing, read-only, daemon unavailable, recovery required (e.g. `LEDGER_ROLLED_BACK`, `AUTHORITY_UNRESOLVED`, `ANCHOR_DEGRADED`). Denied principals never see private counts.

## 9. Application behaviour [Approved direction; details Proposed]

**Onboarding (first run):** locale and theme → existing or new vault → daemon connection (start only with consent) → workspace and project → agent discovery (read-only detection of Claude Code/Codex configuration) → permission preview (exact files the integration would change, as `connect --dry-run` shows) → explicit authorization → verification (`doctor`). No automatic agent integration, no automatic model download.

**Settings, four classes:** local UI preferences (theme, locale, layout; stored by the app); OS-specific settings (autostart, file associations; Desktop only; each change explicit); canonical service settings (read from and written to the daemon through the API, validated there); security and authorization policy (grants, sharing, consent, tokens; owner-only, enforced by the service). **The frontend is never the security authority.**

**Human editing contract (UI-AND-UX, unchanged):** local draft → field/edge diff and dependency-impact preview (`impact`, incomplete preview flagged) → submit with `expected_revision` and an idempotency key → on conflict keep the draft and show base/current/incoming for explicit reconciliation → canonical commit acknowledgement (commit id, affected validity) → revert as a new validated commit. No silent overwrite, no silent discard.

## 10. Feature sequencing

| Feature | Backend capability today | Security assessment needed before UI |
| --- | --- | --- |
| **Initial scope (WP-06I)** | | |
| Onboarding | partial (CLI `connect --dry-run`, `doctor`); G5 | integration preview must equal what is applied |
| Overview and health | `health`, `status`, indexing | no private counts for non-owners |
| Workspaces and projects | list/create | rename/delete absent |
| Memory Editor | full CRUD, history, revert, impact | editing contract §9 |
| Search | lexical search with pagination | no dense/hybrid |
| History and diff | commits, diff, blame, tags | |
| Agent management | principals, grants, consents, sharing (HTTP); connect/disconnect CLI-only (G4) | owner-only; no shell execution |
| Settings | §9 classes | |
| Privacy Center | redaction plan/confirm, session purge, consent, sharing | two-step confirmation; explains what is and is not erased (not forensic) |
| Vault and backup | backup over HTTP; restore/lineage CLI-only (G4) | protected restore stays the only path |
| Diagnostics | `doctor` (CLI), `status`, resources | no secrets in exported diagnostics |
| **Advanced scope (WP-06J)** | | |
| Knowledge Graph | relations list; bounded neighbourhood missing (G9) | hidden-record-safe counts |
| Dependency and Impact Analyzer | `impact`, `revalidate` | |
| Branch and Merge, Conflict resolution | internal only (M5-I) | ADR-0054 review, hidden-row caps |
| Context Inspector | receipts, replay, delivery | receipts never show unauthorized identifiers |
| Session Explorer | sessions, events, checkpoints | transcript content sensitivity |
| Operation recovery | `operation_status`; recovery CLI-only | consent scope |
| Advanced retrieval and resources | internal (dense, hybrid, resources) | end-to-end deadline, v2 evaluation |

An interface being planned never makes an internal capability public.

## 11. Test strategy [Proposed]

* **Contract:** OpenAPI drift (exists); a compatibility check of the contract against the previous released version; the shared conformance suite (§5) for every SDK against a real daemon with synthetic data.
* **SDK:** unit tests of the idiomatic layer, retry/idempotency/cancellation tests with fault injection, packaging tests in clean virtual environments (Python) and clean Node projects (TS).
* **Frontend:** type-check, lint, unit tests (Vitest, MIT), component tests (Testing Library, MIT), accessibility checks (axe-core), end-to-end (Playwright, Apache-2.0) against the local Web build and a real daemon; Tauri smoke tests per OS (WebDriver support to be evaluated).
* **Security:** CSP, capability and IPC allow-list tests, credential-never-in-webview test, CSRF/Origin/Host tests for the Web channel, dependency and licence audit (`cargo-deny` Apache-2.0 candidate; an npm/Python equivalent [Decision]).
* **Product conformance (WP-06M):** scripted journeys of PRODUCT-VISION and UI-AND-UX acceptance (manual edit → visible commit; conflict keeps draft; denied items never shown; daemon unavailable state) on Windows, macOS, Linux.

## 12. Proposed repository layout (monorepo; Rust crates stay where they are)

```text
crates/                      existing Rust workspace (unchanged)
contracts/openapi.json       canonical HTTP contract (generated)
contracts/conformance/       shared SDK conformance fixtures            (WP-06C)
sdks/python/                 Python SDK                                 (WP-06D)
sdks/typescript/             TypeScript/JavaScript SDK                  (WP-06E)
apps/desktop/                Tauri v2 shell                             (WP-06K)
apps/web/                    local Web entry                            (WP-06L)
packages/{app,ui,api-client,i18n,platform,config}/                      (WP-06F to WP-06H)
skills/  docs/  eval/  scripts/  tools/  spikes/   (unchanged)
.github/workflows/           ci.yml (+ frontend and SDK jobs when present), release workflows later
pnpm-workspace.yaml, package.json   (WP-06F; frontend and TS SDK only)
```

`docs/ARCHITECTURE.md` earlier listed `crates/memory-mcp` and `adapters/`; MCP and adapters live in `memory-agent` today and are not moved. `sdks/dotnet` is not created until its wave.

## 13. Distribution and release strategy [Proposed; no publication authorized]

| Artifact | Contract (proposed) | Notes |
| --- | --- | --- |
| Core CLI + daemon (`kaiwen-memory`) | per-platform archives (Windows first), SHA-256, signatures, provenance; per-user install, no admin | the daemon and MCP/hook entry points are the same binary today |
| MCP integration | shipped in the same binary; client configuration written only by `connect` with dry-run and rollback (ADR-0017) | remote MCP and public plugin directories deferred |
| Python SDK | PyPI candidate; trusted publishing | name availability unverified [Decision D-10] |
| TypeScript/JS SDK | npm candidate; provenance | scope/name unverified [Decision D-10] |
| Desktop installers | Tauri bundles per OS, signed; updater only with signed manifests | code-signing identity [Decision D-11] |
| Local Web assets | built into the release and served by the daemon (if §6.5 is accepted) | never fetched at runtime |
| Documentation | versioned docs with compatibility tables | |

Release engineering items: reproducible builds and lockfiles (Cargo.lock exists; pnpm and Python lockfiles to come); licence checks for Rust, npm and Python dependencies; binary licence bundle (still missing, THIRD-PARTY); SBOM (Syft candidate, Apache-2.0) and build provenance; artifact checksums and signing (Sigstore cosign candidate, Apache-2.0, or platform signing); installer lifecycle (install, upgrade, uninstall keeps the vault); update compatibility (daemon ↔ app ↔ SDK ranges, §5); database migration safety (pre-migration backup exists; no in-place downgrade); clean-environment installation tests; private vulnerability reporting (currently **disabled** on the repository); release notes and compatibility documentation. No crate becomes a public package by default (`publish = false` stays until a per-crate decision).

## 14. Production gates (preserved, none waived)

Three distinct gates: **internal development** (current), **experimental distribution** (v0.x alphas/betas), **production acceptance** (v1.0). The experimental-distribution gate requires a **feature-specific security acceptance** for every distributed capability (e.g. the UI channel, SDK credential handling, installer and updater, MCP exposure) in addition to signed artifacts, explicit "experimental" labelling, documented limits and no production claim; signing and labelling alone never satisfy it (maintainer, 2026-12-14). Open blockers carried forward: universal agent-write consent enforcement; sessions required on captured events; same-OS-user security boundary; independent privacy and MCP security review (and HTTP parser fuzzing, ADR-0023); Windows writer timeout (cause unknown); power-loss durability (B, C-2, WP-05B); authority and ledger recovery limits; real process-termination verification; cross-platform live integration validation; retrieval performance (lexical/compilation Q5 not met) and the end-to-end inference deadline; independent retrieval-quality evaluation (v2); model and retrieval strategy selection; token expiry and per-principal quotas; binary licence bundle. The new UI channel (§6.5) and SDK distribution add their own security reviews to the production gate.

## 15. WP-06 packages, requirements and dependencies

| WP | Scope | Requirements / gates | Depends on |
| --- | --- | --- | --- |
| 06A | this plan | R-23, R-24, R-26 planning | — |
| 06B | organization transfer and repository governance (rulesets, private vulnerability reporting, Actions policy) | R-19, M7 security process | 06A; separate authorization |
| 06C | API contracts (G1–G10 designs, error catalogue, compatibility, conformance fixtures) and Core/CLI/Daemon distribution design | R-13, R-24, R-26, R-19 | 06A (06B preferred first for URLs) |
| 06D | Python SDK | R-24 | 06C |
| 06E | TypeScript/JavaScript SDK | R-24 | 06C |
| 06F | frontend monorepo foundation (pnpm, Vite, TS, lint, test, CI) | R-23 | 06A; dependency review |
| 06G | shared shadcn/ui design system (`packages/ui`) | R-23, accessibility | 06F |
| 06H | shared React application shell, i18n, theming, routing, platform interface | R-23 | 06G; api-client from 06E or generated in 06C |
| 06I | initial feature modules | R-16 (UI), R-17, R-18, R-23 | 06H; G2/G4/G5 designs |
| 06J | advanced feature modules | R-21, R-22, R-23 | 06I; each feature's own gate |
| 06K | Tauri Desktop integration | R-23, ARCHITECTURE deployment modes | 06H; G1/G2 for Desktop |
| 06L | local Web integration | R-23, SECURITY "browser UI" row | 06H; G1/G2 ADR and review |
| 06M | product conformance and end-to-end verification | M6 gate "human editor and cross-platform integration" | 06I, 06K, 06L, 06D, 06E, 06N, 06O |
| 06N | **Antigravity integration** (explicit M6 deliverable; proposed slot) | R-14, R-25, INTEGRATION-SPEC adapter manifest | 06C; verified Antigravity capabilities (M0-C R03); separate live-test authorization |
| 06O | **Git evidence hooks** (explicit M6 deliverable; proposed slot) | R-25, R-06 (evidence) | 06C; evidence API contract |

**Safe parallelism:** 06D ∥ 06E after 06C; 06F/06G ∥ 06C/06D/06E (separate files, no contract change); 06K ∥ 06L after 06H (separate apps; both depend on the shared shell). **Not parallel:** anything that changes the HTTP contract (only 06C); 06I before G2/G4 are designed. Antigravity (06N) and Git evidence hooks (06O) are explicit M6 deliverables; both can run in parallel with 06D to 06L once 06C has fixed the contracts they use; neither is implemented by this plan.

## 16. Open-source adoption and reuse matrix

Observed 2026-12-14 (GitHub/npm metadata). "Use" = architectural reference (Ref), dependency (Dep), component reuse (Comp), testing (Test). No code is copied; any future source reuse must record upstream, revision and licence (NOTICE).

**Previously approved / established references (unchanged; reassessed):**

| Project | Licence | Use | Relevance to M6 | Decision |
| --- | --- | --- | --- | --- |
| AvenoxBeyin (`avenoxai/avenoxbeyin`, v3.28.0) | MIT | Ref | agent-assisted setup, managed configuration → onboarding | keep as reference |
| MemPalace (`milla-jovovich/mempalace`, v3.12.0) | MIT | Ref | capture/adapters (R01 still open) | keep; R01 unchanged |
| Mem0 (`mem0ai/mem0`) | Apache-2.0 | Ref | Python/TS SDK developer experience | reference for SDK ergonomics |
| Graphiti (`getzep/graphiti`) | Apache-2.0 | Ref | temporal graph UI concepts | reference only |
| Basic Memory (`basicmachines-co/basic-memory`, v1.1.0) | **AGPL-3.0** | Ref | manual editing ergonomics, Markdown | **reference only; no code reuse** |
| Hindsight (`hindsightai/hindsight`, v1.3.2) | MIT | Ref | evidence presentation | reference only |
| agent-git (`2aronS/agent-git`) | MIT | Ref | versioning UX of a direct competitor | reference only |
| Dolt (`dolthub/dolt`, v2.8.3) | Apache-2.0 | Ref | branch/merge/diff UX | reference only |
| LongMemEval | MIT | Test | evaluation (M5/M7) | unchanged; not M6 |
| LoCoMo (`snap-research/locomo`) | **CC BY-NC 4.0** | Test | evaluation | **non-commercial terms: never redistributed or bundled** |
| MCP specification | repository licence "Other" (verify) | Ref | MCP version negotiation (R07) | unchanged |
| Agent Skills specification | — | Ref | skills (ADR-0016) | unchanged |

**Newly proposed product and distribution references (Ref only):**

| Project | Licence | Lesson / evaluation question |
| --- | --- | --- |
| Ollama (`ollama/ollama`, v0.40.22) | MIT | local daemon + CLI + official Python/JS libraries; per-OS installers; explicit browser-origin allow-list setting (contrast with our no-CORS rule) |
| Qdrant (`qdrant/qdrant`, v1.20.3) | Apache-2.0 | Rust service with clients in many languages; how its clients are generated and wrapped, and its server/client compatibility tables (to verify before citing) |
| LanceDB (`lancedb/lancedb`, v0.42.1) | Apache-2.0 | Rust core embedded into Python/TS via native bindings — the model we explicitly do **not** follow (A2/A3) |
| SurrealDB (`surrealdb/surrealdb`, v4.0.2) | **BSL 1.1** | SDK/server compatibility policy; **reference only** |
| GitHub Desktop (`desktop/desktop`, release-4.0.0) | MIT | history, diff and conflict workflows for non-experts |
| Letta (`letta-ai/letta`, 0.16.8) | Apache-2.0 | agent-memory developer experience and SDK generation (verify how its clients are produced before citing) |

**Approved design standards and potential dependencies awaiting review (nothing installed):**

| Candidate | Observed version | Licence | Use | Recommendation |
| --- | --- | --- | --- | --- |
| React | 19.3.1 | MIT | Dep | approved stack |
| TypeScript | 7.0.2 | Apache-2.0 | Dep (dev) | approved stack; confirm toolchain compatibility of 7.x |
| Vite | 8.4.3 | MIT | Dep (dev) | approved stack |
| shadcn/ui CLI | 4.24.1 | MIT | Comp (copied components) | approved standard |
| Tailwind CSS | 4.3.5 | MIT | Dep | approved stack |
| Tauri v2 (`@tauri-apps/cli` / `api`) | 2.13.x | Apache-2.0 OR MIT | Dep | approved stack |
| pnpm | 12.29.0 (local 11.9.0 present) | MIT | tool | approved; pin via `packageManager` |
| Base UI (`@base-ui/react`) | 1.9.0 | MIT | Dep | proposed foundation [D-02] |
| Radix (`radix-ui`) | 1.8.4 | MIT | Dep | alternative to Base UI; never both |
| React Router | 8.5.4 | MIT | Dep | candidate |
| TanStack Query / Table / Virtual | 5.108.7 / 9.3.1 / 3.15.0 | MIT | Dep | candidates |
| Zustand | 5.1.0 | MIT | Dep | candidate, only if needed |
| Lucide (`lucide-react`) | 1.91.0 | ISC | Dep | shadcn default icons |
| cmdk, sonner | 1.1.1, 2.0.8 | MIT | Dep (via shadcn components) | as pulled by shadcn components |
| Cytoscape.js | 3.35.1 | MIT | Dep | **graph candidate (kept from UI-AND-UX)** |
| React Flow (`@xyflow/react`) | 13.1.0 | MIT | Dep | graph candidate; node-editor oriented |
| CodeMirror 6 | 6.x | MIT | Dep | editor candidate (Markdown, small, accessible) |
| Monaco | 0.58.0 | MIT | Dep | editor alternative; heavy, weaker on mobile/a11y |
| Tiptap / Lexical | 3.35.2 / 0.54.0 | MIT | Dep | rich-text alternatives (Markdown fidelity to verify) |
| `@codemirror/merge`, `react-diff-viewer-continued`, `jsdiff` | 6.13.0, 4.4.0, — | MIT, MIT, BSD-3-Clause | Dep | diff-view candidates (the canonical diff comes from the service) |
| i18next + react-i18next / FormatJS / Lingui | 27.2.12 + 18.0.3 / react-intl 12.2.3 / 6.13.0 | MIT / BSD-3-Clause / MIT | Dep | i18n candidates [D-03] |
| openapi-typescript (+ openapi-fetch) / @hey-api/openapi-ts | 7.13.0 / 0.99.0 | MIT | Dep (dev) | TS generator candidates [D-04] |
| openapi-python-client / OpenAPI Generator | 0.30.0 / 7.28.0 | MIT / Apache-2.0 | Dep (dev) | Python generator candidates [D-04] |
| progenitor (Rust client generator) | — | **MPL-2.0** | Dep (dev, later wave) | file-level copyleft: evaluate generated-code terms before use |
| httpx, pydantic | 0.29.0, 2.14.4 | BSD-3-Clause, MIT | Dep | Python SDK candidates |
| Vitest, Testing Library, Playwright | 5.1.2, 16.3.3, 1.66.0 | MIT, MIT, Apache-2.0 | Test | candidates |
| axe-core | 4.14.1 | **MPL-2.0** | Test only | acceptable as a test tool (not shipped) |
| Storybook / Ladle | 11.0.5 / 5.1.1 | MIT | tool | optional [D-06] |
| cargo-deny, Syft, cosign | 0.22.3, 1.57.2, — | Apache-2.0 | tool | release-engineering candidates |

**Graph library comparison (selection in WP-06J, not now):** Cytoscape.js is graph-analysis oriented (layouts, large graphs, canvas rendering, framework-agnostic; accessibility must come from the mandatory list alternative); React Flow renders nodes as React/DOM elements (native fit with shadcn styling and keyboard focus, better for small, editable diagrams, heavier for large graphs). Criteria: bounded-subgraph performance on the declared fixture, keyboard and screen-reader story, offline bundle size, licence, maintenance. **Rejected / deferred:** any competing general-purpose design system (MUI, Chakra, Ant Design, Mantine) — rejected by A6; graph databases — rejected (maintainer 2026-12-10); Electron — not selected (Tauri approved).

## 17. Organization-transfer preflight (inspection only; transfer is WP-06B)

**Outcome (WP-06B, 2026-12-15):** transferred to `kaiwen-technologies/kaiwen-memory` by a GitHub ownership transfer; repository id `1480832403`, history (377 commits on `main`), 70 branches, 69 pull requests and `main` `9a4b7df` (tree `40af259`) unchanged; public; old web and Git URLs redirect. Applied, repository-scoped: `main` ruleset, merge commits only, private vulnerability reporting, Actions limited to the pinned checkout action with SHA pinning required; secret scanning and push protection re-enabled after the transfer turned them off. The table below is the preflight as observed before the transfer (history).

| Item | Observed 2026-12-14 | Transfer note |
| --- | --- | --- |
| Identity | `ImtheKaiwen/kaiwen-memory`, public, not a fork, default branch `main`, Apache-2.0 detected | target `kaiwen-technologies/kaiwen-memory`: organization exists (3 public repositories); the target name is free |
| History, branches, PRs | 67 pull requests (all closed/merged), 68 remote branches, 0 tags, 0 releases | history and PRs move with a GitHub transfer; stale branches may be pruned before (decision) |
| Issues | none | |
| Rulesets / branch protection | none (`main` unprotected) | define rulesets in the organization **before** contributors are added |
| Actions | enabled, all actions allowed, SHA pinning not required (workflows pin by SHA anyway) | restrict to selected/verified actions; require SHA pinning |
| Environments, secrets, variables | 0 / 0 / 0 (metadata only) | nothing to migrate; release environments created later with protection |
| Security features | secret scanning and push protection on; Dependabot security updates off; **private vulnerability reporting off** | enable private reporting (SECURITY.md process) |
| Merge settings | merge, squash and rebase allowed; branches not deleted on merge | decide a merge policy |
| Release workflows | none | created in WP-06C or later |
| URLs in the repository | 5 documents link `github.com/ImtheKaiwen/kaiwen-memory` (CURRENT-STATE and four reports, CI run links); no package metadata has a repository URL | GitHub redirects old URLs; update living documents, keep historical reports unchanged |
| Git remotes and worktrees | local clone plus worktrees (`kaiwen-memory-adr`, `-wp05b`, `-wp06a`) use `origin` = old URL | `git remote set-url` once, worktrees share it |
| Licence, NOTICE | "Copyright 2026 Kaiwen" | unchanged unless the maintainer decides otherwise |
| After transfer | — | re-run CI on `main`, check Actions permissions, re-check redirects, update badges/links |

## 18. Remaining decision register

| ID | Decision needed | Needed before |
| --- | --- | --- |
| D-01 | ~~Authorize the WP-06B transfer, rulesets, private vulnerability reporting, merge policy~~ — done in WP-06B (2026-12-15); remaining: branch cleanup, required-approval count once more maintainers exist | later |
| D-02 | Confirm Base UI (preferred) after compatibility and accessibility verification, else Radix | WP-06F/06G |
| D-03 | Install the i18n library (i18next + react-i18next preferred) | WP-06H |
| D-04 | OpenAPI generators for Python and TypeScript (and later Rust) | WP-06C/D/E |
| D-05 | Local Web channel: daemon-served same-origin UI with cookie session + CSRF (ADR) vs Desktop-only first | WP-06C/06L |
| D-06 | Isolated component environment (Storybook, Ladle or none) | WP-06G |
| D-07 | Graph library (Cytoscape.js vs React Flow) and editor (CodeMirror vs alternatives) | WP-06J / WP-06I |
| D-08 | Which owner-offline operations (restore, lineage, connect) get a Desktop-native path, and how | WP-06I/K |
| D-09 | Short-lived UI/SDK credentials, token expiry policy (ADR-0023 pre-release item) | WP-06C |
| D-10 | Package names, registries, versions; whether any crate is published | first distribution |
| D-11 | Code-signing identities and update channel | first installer |
| D-12 | Node and Python minimum versions supported by the SDKs | WP-06D/E |
| D-13 | Authorization of WP-06N (Antigravity, incl. live checks) and WP-06O (Git evidence hooks) in their proposed slots | before 06N/06O |
| D-16 | Accept ADR-0055 (UI boundary) and the review required before implementing it | WP-06K/06L |
| D-17 | Approve generator acquisition (openapi-python-client, openapi-typescript/openapi-fetch) | WP-06D/06E |
| D-18 | Package names and npm scope creation (`kaiwen-memory` on PyPI, `@kaiwen-technologies/memory` or `kaiwen-memory` on npm) | first SDK distribution |
| D-19 | Pagination for the seven unbounded list endpoints (G6) | WP-06I |
| D-15 | Privacy and retention contract for persistent drafts (until then: session-only drafts) | WP-06H/06I |
| D-14 | npm/Python licence and vulnerability audit tooling | WP-06F/D |

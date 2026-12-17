# Human editing, desktop and web UX

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## M6 decisions (2026-12-14)

Approved by the maintainer and planned in the [M6 product and distribution plan](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md) (§6 to §10): React, TypeScript, Vite, shadcn/ui (the single canonical design system), Tailwind CSS, Tauri v2 for Desktop, pnpm workspace; Desktop and local Web share one React application, feature modules and one UI package, with platform adapters; English (source) and Turkish; light, dark and system themes; command palette (Ctrl/Cmd+K) and a central shortcut registry; WCAG 2.2 AA as an engineering target. Nothing is implemented. Proposed there, awaiting decisions: Base UI as the single shadcn primitive foundation (Radix as the alternative), the i18n library, and the browser channel (the daemon refuses every request with an `Origin` header today, so a webview or browser cannot call it directly).

## Component policy: shadcn-first (permanent)

Order of preference for every UI need: (1) an existing shared shadcn component in `packages/ui`; (2) an official shadcn component or registry item compatible with Base UI (style `base-vega`); (3) an official block, composition example or documented pattern; (4) a thin reusable composition of existing components; (5) custom code only when 1 to 4 cannot satisfy the need, with a written justification. Primitives are never recreated, no competing component library is added, Base UI stays the only primitive foundation, and third-party registries need a source, licence, dependency, maintenance and security review before adoption. Official sources: <https://ui.shadcn.com/docs/components>, <https://ui.shadcn.com/blocks>, <https://ui.shadcn.com/docs/registry>, <https://github.com/shadcn-ui/ui>. The audit, coverage matrix and block candidates are in [ui/COMPONENT-COVERAGE.md](ui/COMPONENT-COVERAGE.md).

## Server-state cache, freshness and privacy

Cached server state is **discarded, never refreshed in place** (M6 plan D-15): on redaction, session purge, authorization or consent change, credential change, workspace change and vault replacement, and on an API error code that says so (`MEMORY_REDACTED`, `REDACTION_PENDING`, `SESSION_PURGED`, `CONVERSATION_PURGED`, `AUTHORIZATION_CHANGED`, `PRINCIPAL_REVOKED`, `CONSENT_NOT_CURRENT`, `UNAUTHENTICATED`). Mounted observers move to a fresh query through the discard epoch in the query key.

`staleTime` (30 s) is a **freshness threshold that schedules refetches. It is not an eviction, not a deletion guarantee, not an expiry of what is displayed and not a privacy bound**: stale data stays in the cache, and a mounted observer keeps showing it until a discard removes it. `gcTime` only collects queries nobody observes. Neither limits how long redacted or no-longer-authorized content stays visible. Content disappears only through a discard, so the discard triggers are the privacy mechanism, and they are only as complete as the signals the client receives (an error answer for a request it happens to make, or a reported vault identity).

**Before real daemon connectivity is enabled** (mandatory gates: the privacy-freshness policy below and the G3 change notification of the [M6 plan](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md), or an accepted equivalent; [ADR-0055](adr/0055-ui-transport-and-authentication-boundary.md) stays Proposed until the maintainer accepts it), a verified privacy-freshness policy must be accepted: how quickly a redaction, purge or authorization change reaches a UI that is showing the affected content, using a change-notification mechanism (for example authorized events, see "UX and performance requirements") or an equivalent revalidation mechanism, with a maximum staleness that is measured and tested. Until then real connectivity stays blocked, the browser channel stays blocked on ADR-0055, and the preview and mock adapter are the only data sources. The daemon's health answer reports `api_version` and its own `version` only; the UI never claims a remotely verified contract version (the platform type carries `expectedContractVersion`, the version the application was built against).

Reads are retried only when the error code is in the canonical error catalogue with retry rule `later` or `if_idempotent` AND the actual HTTP status equals the status the catalogue gives for that code; at most twice; HTTP status alone never authorises a retry, and privacy and authorization answers, quotas, unknown codes and client-side conditions are never retried; the allowlist is derived from `contracts/api-catalogue.json` and is never hand-copied.

## UI direction

React + TypeScript + shadcn/ui; no Eleven UI. Tauri v2 is approved for desktop (2026-12-14), with the same shared web frontend and a local daemon client. Cytoscape.js candidate for graph (compared with React Flow in the M6 plan); evaluate large subgraphs and accessibility before committing. No duplicated memory logic in UI. CLI editing ships first; full UI is v0.2–0.3. All visual examples are design intent, not implemented screens.

```mermaid
flowchart LR
  U[Desktop / Web editor] --> P[Preview diff + impact]
  P --> C[Commit with expected revision]
  C -->|success| H[History and graph refresh]
  C -->|conflict| R[Compare base/current/incoming]
  R --> P
```

## Navigation and purpose

| Page | Required behavior |
|---|---|
| Overview | service health, indexing backlog, recent authorized activity |
| Memories | scope filters, full text, evidence and revision badges, create/edit/archive |
| Knowledge graph | bounded visible subgraph, typed edges, expand on demand, keyboard-accessible list alternative |
| Commits / Diff | structured before/after, actor, reason, evidence, revert preview |
| Branches / Conflicts | later branch switch, three-way view, resolution and merge approval |
| Impact / Evidence | reason path, affected claims, pending review, original authorized source |
| Debugger / Timeline | context receipts, delivery state, ranking reasons, event and checkpoint history |
| Agents / Settings | grants, revoke, integration health, capture/retention controls |
| Backup / Export | preview scope, manifest, verified restore, erase caveats |

## Editor workflow

Select scope and logical record; fetch current revision and evidence. Draft locally without mutating memory. Edit text/type/status/importance/pin/links; only authorized roles can verify or alter protected records. Preview field/edge diff and dependency impact; indicate incomplete preview. Require reason for semantic changes (proposed default); submit expected revision and idempotency key. If stale, preserve the draft and show current vs base vs incoming. User may retry after explicit reconciliation; do not silently discard input or overwrite. A successful save displays commit ID and affected status; failed save shows actionable errors. Undo creates a new revert commit after validation.

Markdown export/edit/import provides a second editing surface, not a second storage authority. Preview import changes and resolve stale revisions; never silently apply file watcher changes. Permanent erase has distinct warning and confirmation with scope/history/backup implications.

## UX and performance requirements

Keyboard navigation, visible focus, accessible labels, no color-only status, dark/light shadcn themes, screen-reader friendly table alternative to graph. Virtualize long lists; cursor pagination, capped graph node/edge counts, lazy evidence content and cancelable requests. No giant graph on startup. Show loading, partial result, stale index, unsupported integration and offline/daemon unavailable states. Do not show private record counts to denied principals. No untrusted HTML rendering or remote scripts in desktop; strict CSP and minimal Tauri permissions. UI subscribes to authorized events or polls, with reconnect and refresh semantics; closing UI does not close a separately running daemon.

## Acceptance

Manual edit yields a visible commit; conflicting edit preserves draft; dependency preview and post-save states agree with actual scope; history/diff/revert and privacy settings function without an AI; graph navigation stays responsive on declared fixture; denied items never appear in UI/receipts. Installer and UI pass platform smoke tests and accessibility review before release.

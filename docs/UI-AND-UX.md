# Human editing, desktop and web UX

> **Status:** M0 design baseline (draft) · **Date:** 2026-12-02

## UI direction

React + TypeScript + shadcn/ui; no Eleven UI. Tauri v2 is proposed for desktop, with the same shared web frontend and a local daemon client. Cytoscape.js candidate for graph; evaluate large subgraphs and accessibility before committing. No duplicated memory logic in UI. CLI editing ships first; full UI is v0.2–0.3. All visual examples are design intent, not implemented screens.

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

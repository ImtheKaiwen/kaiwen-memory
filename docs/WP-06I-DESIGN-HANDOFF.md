# WP-06I design handoff (frontend foundation, 2026-12-16)

> **Status:** factual handoff of what exists on the candidate branches (PRs #75 to #77), **implemented on a candidate branch, not merged, not accepted**. It contains no product design and makes no visual decision: every visual or structural choice is listed in [Founder decisions](#founder-decisions-needed-before-product-screens). Source of truth for the component audit: [ui/COMPONENT-COVERAGE.md](ui/COMPONENT-COVERAGE.md).

## 1. Implemented shared frontend packages

Workspace: pnpm, `apps/web` plus `packages/*` (dependency direction enforced by lint and a test). Versions and licences: `packages/config/THIRD-PARTY.md`.

| Package | Holds |
|---|---|
| `@kaiwen-technologies/ui` | 34 official shadcn/ui `base-vega` components on Base UI, neutral light/dark tokens, generic composites (FormField, SearchInput, FilterBar, StatePanel and state presets, ConfirmationDialog, StatusIndicator, DataTable, VirtualList, CommandPalette) |
| `@kaiwen-technologies/i18n` | i18next catalogues (English source, complete Turkish), typed keys, Intl helpers, error-code mapping |
| `@kaiwen-technologies/app` | provider composition, theme (light, dark, system) and language preference, shortcut and command registries, Ctrl/Cmd+K palette, route registry, not-found page, `/preview` showcase |
| `@kaiwen-technologies/platform` | platform-adapter interface and a synthetic `MockPlatformAdapter` only |
| `@kaiwen-technologies/api-client` | SDK type re-exports, query-key factory, discard-on-change cache invalidation, in-memory drafts, catalogue-derived read-retry policy |
| `@kaiwen-technologies/config` | shared TypeScript, ESLint, Prettier configuration |
| `@kaiwen-technologies/web` (`apps/web`) | Vite shell on the mock adapter; no product page |

## 2. Available official shadcn components (34, counted 2026-12-16)

accordion, alert, alert-dialog, badge, button, button-group, card, checkbox, dialog, dropdown-menu, empty, field, input, input-group, kbd, label, pagination, popover, progress, radio-group, scroll-area, select, separator, sheet, skeleton, spinner, switch, table, tabs, textarea, toast, toggle, toggle-group, tooltip.

Not adopted yet but verified to exist in `base-vega` (see coverage section 3): sidebar, breadcrumb, navigation-menu, context-menu, collapsible, combobox, resizable, drawer, avatar, hover-card, chart, code-block, calendar.

## 3. Justified custom components

| Component | Why custom |
|---|---|
| CommandPalette (decision CP-1) | The official `command` needs `cmdk`, which depends on Radix; Radix is refused. Built from official Dialog, InputGroup and Kbd. |
| VirtualList | No official virtual list; thin wrapper over `@tanstack/react-virtual`. |

Other composites are thin wrappers that render official parts (coverage section 2.2).

## 4. Official block candidates (nothing adopted)

From coverage section 5: application shell (`sidebar-07`, `-16`, `-08`, `-09`), dashboard (`dashboard-01`), Data Table pattern (already behind `DataTable`), settings and forms (compositions of Field), navigation variants (`sidebar-03`, `-05`, `-10`, `-13`). Candidates for structure only.

## 5. Theme and i18n

Light, dark and system theme through tokens in `packages/ui/src/styles` (neutral values: no brand colour or font). English and Turkish; language and theme are the only web-storage entries. All shared components take caller-supplied accessible strings.

## 6. The `/preview` showcase

Internal, synthetic data, development only (or `VITE_KAIWEN_PREVIEW=1`); excluded from the production bundle (`fe:check-bundle`).

```
pnpm -C <repo> install --frozen-lockfile
pnpm run fe:dev            # then open http://127.0.0.1:5173/preview
```

Other commands: `pnpm run fe:typecheck`, `fe:lint` (includes the format check), `fe:test`, `fe:build`, `fe:check-bundle`.

## 7. Planned product screens (from the canonical plan)

Source: [UI-AND-UX, "Navigation and purpose"](UI-AND-UX.md#navigation-and-purpose) and the editor workflow in the same document; application behaviour in the [M6 plan, section 9](M6-PRODUCT-AND-DISTRIBUTION-PLAN.md#9-application-behaviour-approved-direction-details-proposed) (onboarding, four settings classes). Feature sequencing: M6 plan section 10. None of these exists.

| Planned screen | Reusable official building blocks (structure only) |
|---|---|
| Overview | card, badge, StatusIndicator, skeleton; `dashboard-01` and `chart` as later candidates |
| Memories (list, edit, archive) | DataTable (table, pagination), FilterBar, SearchInput, select, toggle-group, badge, sheet or dialog, FormField (field, input, textarea), ConfirmationDialog, VirtualList |
| Knowledge graph | list/table alternative from DataTable; graph library undecided (M6 plan section 16); tooltip, popover |
| Commits / Diff | table, tabs, badge, scroll-area, ConfirmationDialog (revert preview); `code-block` as a later candidate |
| Branches / Conflicts | tabs, card, alert, ConfirmationDialog |
| Impact / Evidence | table, accordion, badge, alert, empty |
| Debugger / Timeline | table, VirtualList, accordion, badge |
| Agents / Settings | field, switch, select, radio-group, checkbox, ConfirmationDialog, alert |
| Backup / Export | field, progress, alert, ConfirmationDialog with typed confirmation |
| Onboarding | field, input-group, button, progress, alert, StatePanel |
| Global | command palette, toast, kbd shortcut hints, DisconnectedState, empty states |

## Founder decisions needed before product screens

Brand identity; colour palette; typography; application shell; sidebar structure; navigation hierarchy; information density; memory editor layout; dashboard composition; responsive behaviour; Knowledge Graph presentation (and graph library).

## Security dependencies (unchanged by this handoff)

* [ADR-0055](adr/0055-ui-transport-and-authentication-boundary.md) is **Proposed**; the browser channel and authentication stay blocked on it.
* A verified privacy-freshness policy and the G3 change notification (or an accepted equivalent) are mandatory before real daemon connectivity ([UI-AND-UX](UI-AND-UX.md#server-state-cache-freshness-and-privacy)). `staleTime` is a refetch-scheduling threshold, not a privacy, deletion or eviction guarantee; discards are the only mechanism that removes content.
* There is **no real connectivity**: the UI uses the mock adapter and synthetic data only.
* Reads are retried only for catalogued error codes (rule `later` or `if_idempotent`) whose actual HTTP status equals the catalogued status; status alone never authorises a retry.
* Distribution artefacts must include the shadcn/ui MIT notice and dependency notices (`packages/config/THIRD-PARTY.md`); none exists yet.

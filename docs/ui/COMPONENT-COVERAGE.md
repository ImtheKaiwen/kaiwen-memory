# UI component coverage and shadcn-first policy

> **Status:** WP-06G reconciliation (2026-12-15). Registry data was fetched from `https://ui.shadcn.com/r/styles/base-vega/registry.json` (221 items) on 2026-12-15; nothing here was taken from memory. Block entries are candidates only: no visual design, palette or product page is adopted.

## 1. Policy: shadcn-first (permanent maintainer order)

Every UI need is satisfied by the first applicable rung, in this order:

1. an existing shared shadcn component already in `packages/ui`;
2. an official shadcn component or registry item for the `base-vega` style (Base UI) that is not yet in the repository;
3. an official shadcn block, composition example or documented pattern;
4. a thin reusable composition of existing components (a wrapper keeps an application-friendly API; it renders the official parts);
5. custom code, only when rungs 1 to 4 cannot satisfy the need, with a written justification in the table in section 2.

Rules that follow from it:

* Never recreate a primitive that a rung 1 to 3 item provides. No competing component library; Base UI stays the only primitive foundation (Radix and cmdk are refused, see CP-1).
* Add an official item only when the foundation or the showcase uses it; no unused placeholders and no bulk registry install.
* Official sources: <https://ui.shadcn.com/docs/components>, <https://ui.shadcn.com/blocks>, <https://ui.shadcn.com/docs/registry>, <https://github.com/shadcn-ui/ui>. Per-item JSON: `https://ui.shadcn.com/r/styles/base-vega/<name>.json`.
* Sources are transcribed (the shadcn CLI is not run) with a provenance header (registry URL, item, retrieval date). Allowed edits: import paths, lucide icons, no `"use client"`, formatting, and replacing built-in English strings with required props (EN and TR come from the application). Record the item and any new dependency in `packages/config/THIRD-PARTY.md`.
* Third-party or community registries (anything other than `ui.shadcn.com`) need a documented review of source, licence, dependencies, maintenance and security before adoption. None is adopted.
* New dependency checklist for an official item: verify the package on npm and GitHub, exact version, licence, lifecycle scripts (ignore-scripts stays on), pin exactly, keep the lockfile frozen-installable.

## 2. Audit of `packages/ui`

Classes: **P** official primitive (transcribed base-vega source), **B** official block or documented pattern, **W** thin project wrapper (renders official parts), **C** justified custom, **D** unnecessary duplicate (replaced).

### 2.0 Count of adopted official components

**34** official shadcn/ui `base-vega` components are adopted in `packages/ui/src/components/ui` (verified 2026-12-16: 34 `.tsx` files, each with a `// Provenance: shadcn/ui "base-vega"` header and the upstream MIT licence and copyright line; the maintainer's figure of 34 matches). List: accordion, alert, alert-dialog, badge, button, button-group, card, checkbox, dialog, dropdown-menu, empty, field, input, input-group, kbd, label, pagination, popover, progress, radio-group, scroll-area, select, separator, sheet, skeleton, spinner, switch, table, tabs, textarea, toast, toggle, toggle-group, tooltip. The composites in `src/components/composites` are not counted (project wrappers, `CommandPalette` and `VirtualList` are the justified customs).

### 2.1 Official primitives (`src/components/ui`)

| File | Class | Decision and reason |
| --- | --- | --- |
| accordion, alert-dialog, badge, button, card, checkbox, dialog, dropdown-menu, input, label, pagination, popover, progress, radio-group, scroll-area, select, separator, sheet, skeleton, switch, table, tabs, textarea, toast, tooltip | P | Kept (existing, unchanged). |
| alert, button-group, empty, field, input-group, kbd, spinner, toggle, toggle-group | P | **Added in this reconciliation** because composites and the showcase now use them; see section 4. |

### 2.2 Composites (`src/components/composites`)

| File | Class | Decision | Reason |
| --- | --- | --- | --- |
| form-field.tsx | W (was D) | Rebuilt on official **Field** (FieldLabel, FieldDescription, FieldError). Render-prop API kept. | The hand-made label/description/error layout duplicated Field; the render-prop that wires `id`, `aria-describedby`, `aria-invalid` is useful behaviour and stays. |
| search-input.tsx | W (was D) | Rebuilt on official **InputGroup** (addon icon, input, `InputGroupButton` clear). API and Escape-to-clear kept. | Absolute-positioned icon and button duplicated InputGroup. |
| state-panel.tsx | W (was D) | Rebuilt on official **Empty** parts; the title is a real heading (`role="heading"` with `aria-level`), because Empty renders a div. | The dashed panel duplicated Empty. |
| states.tsx: EmptyState, PermissionDeniedState, DisconnectedState, ErrorState, ReadOnlyState | W | Kept as semantic presets over StatePanel (Empty) with `role="alert"` where a failure must be announced. | They carry project rules (empty is not disconnected, no private counts) and tone/icon presets; the layout is official. A full-width banner is `Alert` (used directly, see showcase). |
| states.tsx: LoadingState | W | Kept; now official **Skeleton** rows or official **Spinner** (`variant="spinner"`), one polite status announcement. | Skeleton was already used; Spinner added for short waits. |
| status-indicator.tsx | W (was D) | Rebuilt on official **Badge** with semantic tone classes plus icon and text. | The hand-made pill duplicated Badge; status is never colour alone. |
| filter-bar.tsx | W | Kept as a layout group (accessible name, active count, reset, live summary). Controls are official Select, Toggle Group, Button Group, Popover supplied by the caller. | There is no official "filter bar"; this is rung 4 and holds no primitive of its own. |
| confirmation-dialog.tsx | W | Kept over official **Alert Dialog**; typed destructive confirmation uses official **Field**. | The typed-phrase gate is project behaviour and must stay a thin composition. |
| data-table.tsx | B + W | Kept: official **Table** plus the documented TanStack **Data Table** pattern (`manualPagination`, Previous/Next buttons as in the official example). Cursor pagination kept. | Matches the official pattern; the wrapper adds caption, loading, empty and live page summary, and never slices data client-side. |
| virtual-list.tsx | C | Kept: `@tanstack/react-virtual` with a focusable scroller and `aria-posinset`/`aria-setsize`. | shadcn has no virtual list; TanStack Virtual is the library the official data-table documentation points to for large lists. Justification: rung 5, nothing official exists. |
| command-palette.tsx | C | Kept as a **justified custom** (CP-1), now composed from official **Dialog**, **InputGroup** and **Kbd**. | See CP-1. |

### CP-1: command palette decision

The official base-vega **command** item (`https://ui.shadcn.com/r/styles/base-vega/command.json`) depends on `cmdk`, which depends on Radix packages. Radix is forbidden here (lint rule and test). The Base UI-compatible official alternatives are **combobox** (`@base-ui/react`, popup based) and Dialog; a combobox popup is not an inline, always-open, grouped command list, and the official Base UI Autocomplete/Combobox inline list needs separate evaluation (focus, IME, grouped results, live region). Until that evaluation, the palette keeps its audited ARIA 1.2 combobox/listbox (IME guard, scroll-into-view, EN/TR strings, axe-tested) inside the official Dialog. Re-evaluate when shadcn publishes a Base UI-native command, or when the Base UI Combobox inline mode is verified against `packages/ui/test/composites.test.tsx`. Not a new dependency, not a competing library.

### 2.3 Other files

| File | Class | Decision |
| --- | --- | --- |
| src/lib/utils.ts (`cn`) | P | Official `cn` helper. |
| src/styles/index.css, tokens.css | C | Semantic design tokens (success/warning/info/danger, contrast-tested). Required by the rungs above; visual palette is not final. |
| src/index.ts | W | Central export point; every package imports from `@kaiwen-technologies/ui`. |
| test/* | n/a | Behaviour, axe (light and dark), token contrast, string-extraction tests. |

### 2.4 Showcase (`packages/app/src/preview`, route `/preview`)

The showcase is internal (not a product page), synthetic data only, and not part of production builds. Its strings live in `packages/i18n/src/catalogs/preview-{en,tr}.ts`, registered by the page itself, so neither the code nor the strings reach `apps/web/dist` (verified by `pnpm run fe:check-bundle`, which fails on any showcase marker, chunk name or catalogue string).

| File | Class | Decision |
| --- | --- | --- |
| PreviewPage.tsx | C | Page frame for the showcase (header controls: theme, language, palette) built from official Select, Button and StatusIndicator. Justified: a showcase has no official equivalent. |
| Section.tsx | W | Section heading wrapper (heading focus target for the palette's navigation commands). |
| PrimitivesSection.tsx | B | Official Field, InputGroup, ButtonGroup, ToggleGroup, Kbd, Alert, Spinner and Empty used directly (new). |
| FormSections.tsx, OverlaySections.tsx, StateSections.tsx | W | Compose official primitives and the composites above (forms with validation, dialogs, sheets, menus, tabs, accordion, toast, standard states). |
| DataSections.tsx | B | Official Table plus the Data Table pattern (server-side pagination over 10 000 synthetic rows) and the TanStack Virtual list. |
| SystemSections.tsx | W | Palette and shortcut registry demo, formatting, keyboard notes, responsive layout and cache demos. |
| data.ts | C | Deterministic synthetic data generator. |

## 3. Coverage matrix for upcoming needs

"Verified" means the item exists in the base-vega registry listing fetched 2026-12-15 at `https://ui.shadcn.com/r/styles/base-vega/<item>.json`. "Extra deps" lists npm packages beyond the ones already installed; registry dependencies are other shadcn items.

| Need | Base-vega item (verified) | Extra npm deps | Registry deps | Decision |
| --- | --- | --- | --- | --- |
| Sidebar | `sidebar` | none | button, input, separator, sheet, skeleton, tooltip, `use-mobile` hook | later (application shell, WP-06I+) |
| Breadcrumb | `breadcrumb` | none | none | later (with the shell); showcase if a nested route appears |
| Navigation Menu | `navigation-menu` | none | none | later, only if the shell needs a top menu |
| Menubar | `menubar` | none | dropdown-menu | not needed now (desktop menu is Tauri-native) |
| Context Menu | `context-menu` | none | none | later (record rows, graph) |
| Collapsible | `collapsible` | none | none | later (sidebar groups) |
| Combobox | `combobox` | none (`@base-ui/react` installed) | button, input-group | later (scope and entity pickers; CP-1 candidate) |
| Field | `field` | none | label, separator | **adopted now** |
| Input Group | `input-group` | none | button, input, textarea | **adopted now** |
| Button Group | `button-group` | none | separator | **adopted now** (filter and action groups) |
| Empty | `empty` | none | none | **adopted now** |
| Alert | `alert` | none | none | **adopted now** |
| Spinner | `spinner` | none | none | **adopted now** |
| Kbd | `kbd` | none | none | **adopted now** (shortcut hints) |
| Resizable | `resizable` | `react-resizable-panels` | none | later (split views); new dependency needs review |
| Drawer | `drawer` | none (`@base-ui/react`) | none | later; Sheet covers current needs |
| Toggle / Toggle Group | `toggle`, `toggle-group` | none | toggle | **adopted now** (view and filter toggles) |
| Avatar | `avatar` | none | none | later (actor display) |
| Hover Card | `hover-card` | none | none | later (evidence preview) |
| Chart | `chart` | `recharts@3.8.0` | card | later (dashboard); new dependency needs review |
| Code Block | `code-block` (plus hook `use-highlighted-code`) | `shiki` | button | later (diff/evidence view); new dependency and bundle cost need review |
| Command | `command` | `cmdk` (Radix) | dialog, input-group | **not adopted**: CP-1 |
| Calendar / date picker | `calendar` | `react-day-picker`, `date-fns` | button | later, if a date filter is required |
| Slider, Native Select, Item, Input OTP, Carousel | `slider`, `native-select`, `item`, `input-otp`, `carousel` | input-otp, embla-carousel-react for the last two | varies | not needed |
| Sonner toast | `sonner` | `sonner`, `next-themes` | none | not adopted (Base UI `toast` is used) |

## 4. Items added in this reconciliation

| Item | Registry URL | Retrieved | Extra npm deps |
| --- | --- | --- | --- |
| field | https://ui.shadcn.com/r/styles/base-vega/field.json | 2026-12-15 | none |
| input-group | https://ui.shadcn.com/r/styles/base-vega/input-group.json | 2026-12-15 | none |
| button-group | https://ui.shadcn.com/r/styles/base-vega/button-group.json | 2026-12-15 | none |
| empty | https://ui.shadcn.com/r/styles/base-vega/empty.json | 2026-12-15 | none |
| alert | https://ui.shadcn.com/r/styles/base-vega/alert.json | 2026-12-15 | none |
| spinner | https://ui.shadcn.com/r/styles/base-vega/spinner.json | 2026-12-15 | none |
| kbd | https://ui.shadcn.com/r/styles/base-vega/kbd.json | 2026-12-15 | none |
| toggle | https://ui.shadcn.com/r/styles/base-vega/toggle.json | 2026-12-15 | none |
| toggle-group | https://ui.shadcn.com/r/styles/base-vega/toggle-group.json | 2026-12-15 | none |

All nine use only packages already installed (`@base-ui/react`, `class-variance-authority`, `clsx`, `tailwind-merge`, `lucide-react`). No dependency was added or upgraded.

## 5. Official block candidates (nothing adopted as final design)

Blocks listed in the base-vega registry (`registry:block`) and the documented patterns. Intended reuse is structural only; copy, density, colour and navigation content remain undecided product design.

| Candidate | Source | Intended reuse |
| --- | --- | --- |
| Application shell | `sidebar-07` (collapses to icons), `sidebar-16` (sticky site header), `sidebar-08` (inset), `sidebar-09` (nested) | Starting structure for the application shell: sidebar + breadcrumb header + content. Needs `sidebar`, `breadcrumb`, `collapsible`, `avatar`, `dropdown-menu`. |
| Dashboard | `dashboard-01` (sidebar, charts, data table) | Reference for the Overview page layout and the Data Table pattern; chart and drawer parts would need `recharts`; evaluate later. |
| Tables | Data Table documented pattern (<https://ui.shadcn.com/docs/components/base/data-table>) | Already used by `DataTable` (TanStack Table, server-side pagination). |
| Settings and forms | No settings block exists in base-vega; use `field`, `input-group`, `switch`, `select` per the Field documentation examples | Settings and editor forms are compositions of Field; the login and signup blocks (`login-01` to `-05`, `signup-01` to `-05`) are not used (the product has no sign-in page). |
| Navigation variants | `sidebar-03`, `sidebar-05` (collapsible submenus), `sidebar-10` (popover), `sidebar-13` (dialog) | Candidates for narrow-width navigation. |

Not run: the shadcn CLI, any block installation, `https://ui.shadcn.com/blocks` page rendering (the registry listing was used as the source of truth).

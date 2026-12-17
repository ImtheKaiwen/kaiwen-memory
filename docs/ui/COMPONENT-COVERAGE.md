# UI component coverage and shadcn-first policy

> **Status:** WP-06G, updated 2026-12-17 (62 official components installed, 68 catalogue entries classified: 66 adopted or documented, 2 documented compatibility exceptions; section 6). Registry data was fetched from `https://ui.shadcn.com/r/styles/base-vega/registry.json` (221 items) and the per-item JSON on 2026-12-15 and 2026-12-16; nothing here was taken from memory. Block entries are candidates only: no visual design, palette or product page is adopted.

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

**62** official shadcn/ui `base-vega` components are installed in `packages/ui/src/components/ui` (counted 2026-12-17: 62 `.tsx` files; 34 were adopted on 2026-12-15, `collapsible` and 25 more on 2026-12-16, `chart` and `code-block` on 2026-12-17; `code-block` also brings the official `use-highlighted-code` hook and `lib/highlighter.tsx`). These 62 are installed source files. They are distinct from the 4 catalogue entries that are satisfied without an installed file of the same name: `date-picker` (official composition of Calendar and Popover) and the documented patterns `data-table`, `typography` and `form`. Each file carries a `// Provenance: shadcn/ui "base-vega"` header with the upstream MIT licence and copyright line. The complete list with per-entry status is section 6; the 34 first-adoption files are listed in section 2.1. The composites in `src/components/composites` are not counted (project wrappers; `CommandPalette` and `VirtualList` are the justified customs).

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

### CP-1: command palette decision (re-evaluated 2026-12-16 against the current registry)

Evaluated in the order of the shadcn-first ladder against `https://ui.shadcn.com/r/styles/base-vega/command.json` (re-fetched 2026-12-16):

1. **Official `command`**: still depends on `cmdk` (registry `dependencies: ["cn", "cmdk"]`), which depends on Radix packages. Radix is forbidden (lint rule and test). Not adopted.
2. **Official Base UI composition**: `combobox` (popup based, `Combobox*` parts, `@base-ui/react` only) is the registry's Base UI-native picker; `@base-ui/react@1.9.0` also ships `Autocomplete` with an `inline` mode (types inspected, not spiked). Neither was adopted for the palette: they model a field plus a popup list, not an always-open grouped command list in a Dialog, and replacing the audited orchestration (IME guard on `isComposing`, Home/End, wrap-around skipping disabled rows, `aria-activedescendant`, results live region, field focused before any animation frame, a fresh body per opening) would need a behavioural spike against `packages/ui/test/composites.test.tsx`. That spike has not been done; `combobox` is still a candidate for entity pickers.
3. **Custom orchestration kept**, now carrying the official command visuals: the class strings of the official `Command`, `CommandDialog`, `CommandInput`, `CommandList`, `CommandEmpty`, `CommandGroup`, `CommandItem` and `CommandShortcut` (rounded-xl surface with `p-1`, input row as a quiet `InputGroup` `h-8 border-input/30 bg-input/30`, list `no-scrollbar max-h-72 scroll-py-1 overflow-y-auto`, group headings `px-2 py-1.5 text-xs font-medium text-muted-foreground`, rows `px-2 py-1.5` with `data-selected:bg-muted`, shortcut as muted text). The former native scrollbar with arrow buttons, the heavy full-width bottom border and the non-official spacing are gone. The official list uses native scrolling with a hidden scrollbar (`no-scrollbar`, defined by the official `shadcn/tailwind.css`); this follows the official command rather than a visible ScrollArea. Not a new dependency, not a competing library.

Re-evaluate when shadcn publishes a Base UI-native command, or after the combobox/autocomplete spike above.

### 2.2a WP-E: component-by-component audit against the registry (2026-12-16)

Method: every file in `packages/ui/src/components/ui` was compared with the raw `base-vega` registry JSON (token-level diff after removing comments, imports, `"use client"`, quotes, semicolons and the registry `IconPlaceholder`). Findings:

| Component(s) | Deviation found | Decision |
| --- | --- | --- |
| every other component file present before the 2026-12-16 additions (the 34 adopted on 2026-12-15 except accordion and pagination, which have their own rows; select and dropdown-menu are also detailed below) | No class, variant, padding, radius, animation or focus-state difference. `cn-menu-target`, `cn-menu-translucent`, `cn-rtl-flip` are unresolved style placeholders in the registry JSON (the CLI resolves them per style); kept verbatim, they are no-ops here | Kept official |
| accordion | **Deviation**: the icons lost `data-slot="accordion-trigger-icon"` when `IconPlaceholder` was replaced by lucide icons, so `ml-auto size-4 text-muted-foreground` never applied (24 px icon, not pushed right, not muted) | Restored |
| pagination | **Deviation**: previous/next icons lost `data-icon="inline-start|end"` | Restored |
| (stylesheet) | **Deviation**: the official `@import "shadcn/tailwind.css"` was missing: no `animate-accordion-*` keyframes, no `data-open`/`data-closed`/`data-disabled`/`data-active`/`data-horizontal`/`data-vertical`/`data-selected` custom variants (ScrollArea scrollbar sizing, `data-horizontal:`/`data-vertical:` rules and the `data-selected:` palette rows relied on them), no `no-scrollbar` | Transcribed unchanged to `src/styles/shadcn-tailwind.css` (no `shadcn` package dependency) |
| dialog, sheet, pagination, spinner, toast, field, input-group... | Documented product requirement: built-in English strings (`Close`, `Previous`, `Next`, `Loading`, `Close toast`, `More pages`) became required props so EN and TR come from the app; `showCloseButton` became `closeLabel`; `aria-hidden` on decorative icons; `role="link"` on the pagination anchor; `aria-label` required on `Pagination` | Kept (documented, accessibility and i18n) |
| select | `alignItemWithTrigger` default is `true` in the official source and is kept; the official `select-example` uses both values. The showcase passes `alignItemWithTrigger={false}` so the popup opens below the trigger without covering it | Official default kept; example uses the supported prop |
| dropdown-menu | Compared separately: identical to the official source (Menu positioner, `sideOffset=4`, no item-aligned mode) | Kept |
| composites (command-palette, confirmation-dialog, data-table, filter-bar, form-field, search-input, state-panel, status-indicator, virtual-list) | Not registry items; see section 2.2 | Kept (CP-1 for the palette) |

Added: official `collapsible` (separate component; no dependency).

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

> Superseded on 2026-12-16 by the final per-entry status in section 6 (most items marked "later" below were adopted in the second adoption). Kept as the record of the 2026-12-15 analysis.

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

## 6. Final per-entry status (updated 2026-12-17, 68 entries)

Source: the catalogue inventory of 2026-12-16 (66 live docs entries plus the registry-only `sonner` and `form`). Counts (2026-12-17): EXISTING_OFFICIAL_VERIFIED 35, ADOPTED_OFFICIAL 27 (25 on 2026-12-16, `chart` and `code-block` on 2026-12-17), ADOPTED_OFFICIAL_COMPOSITION 1, DOCUMENTED_PATTERN 3, BLOCKED_COMPATIBILITY 2, BLOCKED_DEPENDENCY_APPROVAL 0. That is 66 entries adopted or documented and 2 documented compatibility exceptions (`command`: needs cmdk and Radix; `sonner`: a second toast library; the Founder decided on 2026-12-17 to keep the Base UI Toast and the CommandPalette and not to add Radix or cmdk). Installed official components (62 files) and documented patterns or compositions (4 entries) are counted separately, see section 2.0. Local-only items (not catalogue entries): the composites of section 2.2 (CommandPalette, ConfirmationDialog, DataTable, FilterBar, FormField, SearchInput, StatePanel and state presets, StatusIndicator, VirtualList), the `use-mobile` hook (registry hook used by Sidebar) and `shadcn-tailwind.css`. Official docs: `https://ui.shadcn.com/docs/components/base/<name>`. The `/preview` showcase lists every entry with its status and shows a working official-pattern example for each adopted one.

| Entry | Status | Note |
| --- | --- | --- |
| accordion | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| alert | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| alert-dialog | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| aspect-ratio | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| attachment | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| avatar | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| badge | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| breadcrumb | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| bubble | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| button | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| button-group | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| calendar | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| card | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| carousel | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| chart | ADOPTED_OFFICIAL | Transcribed 2026-12-17 into packages/ui from the base-vega registry (SHA-256 606103f0...e31db) with recharts 3.8.0 + react-is 19.3.1 (38 new lockfile packages; es-toolkit pinned to 1.53.2), Founder-scoped A2 authorisation 2026-12-17 (Recharts for the official Chart only); chart tokens added; showcase examples in /preview (WP-06H) |
| checkbox | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| code-block | ADOPTED_OFFICIAL | Adopted 2026-12-17 (registry SHA-256 45cbfdcbf683...d23262; hook use-highlighted-code 3d9dce405d31...8819). Founder scoped A2 2026-12-17: shiki 4.6.1 for this component only. Deviation: bounded 11-language table, JS regex engine (upstream default), see section 8 |
| collapsible | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| combobox | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| command | BLOCKED_COMPATIBILITY | Needs cmdk (Radix). CommandPalette custom kept (CP-1) |
| context-menu | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| data-table | DOCUMENTED_PATTERN | Official Table + TanStack Table pattern kept (cursor pagination DataTable composite). @tanstack/react-table stays 8.21.3; the docs now show v9, no upgrade |
| date-picker | ADOPTED_OFFICIAL_COMPOSITION | Popover + Calendar composition (official docs pattern), showcase section Inputs and pickers; no registry item |
| dialog | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| direction | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| drawer | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| dropdown-menu | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| empty | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| field | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| hover-card | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| input | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| input-group | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| input-otp | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| item | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| kbd | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| label | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| marker | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| menubar | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| message | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| message-scroller | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| native-select | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| navigation-menu | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| pagination | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| popover | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| progress | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| questionnaire | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| radio-group | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| resizable | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| scroll-area | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| select | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| separator | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| sheet | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| sidebar | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| skeleton | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| slider | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| spinner | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| switch | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| table | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| tabs | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| textarea | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| toast | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| toggle | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| toggle-group | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| tooltip | EXISTING_OFFICIAL_VERIFIED | In packages/ui; diffed against the registry (section 2.2a) |
| trace | ADOPTED_OFFICIAL | Transcribed 2026-12-16 into packages/ui; showcase example |
| typography | DOCUMENTED_PATTERN | Docs-only utility-class examples; reproduced as a composition in the showcase, no primitive |
| sonner | BLOCKED_COMPATIBILITY | Second toast library plus next-themes. Base UI toast kept |
| form | DOCUMENTED_PATTERN | Registry stub without files; FormField composite over Field covers it |

### 6.1 Adaptations common to the 25 components adopted on 2026-12-16

Provenance header, import paths, lucide icons for `IconPlaceholder` (with `data-slot`/`data-icon` attributes kept and `aria-hidden`), no `"use client"`. Built-in English strings became required props (carousel previous/next `label`, sidebar `mobileTitle`/`mobileDescription` and trigger/rail `label`, breadcrumb `aria-label` and ellipsis `label`, combobox `triggerLabel`/`clearLabel`/chip `removeLabel` (the upstream icon-only buttons have no accessible name; axe flags them), message-scroller button `label`, questionnaire button children); Calendar text comes from the `locale` prop (date-fns) and the `@shadcn/react` Questionnaire primitive accepts translated `children` for progress and errors. Two official hooks needed an eslint exemption (`react-hooks/set-state-in-effect`, carousel and use-mobile), kept as transcribed. New exact dependencies (all MIT, A0): input-otp 1.5.0, embla-carousel-react 8.6.0, react-resizable-panels 4.27.2, react-day-picker 10.0.2, date-fns 4.4.0, @shadcn/react 0.3.1; details and publication dates in `packages/config/THIRD-PARTY.md`. Items whose newest release was under 7 days old at the time were pinned one release back (react-day-picker 10.0.3 and react-resizable-panels 4.27.3/4.27.4 were inside the cooldown). The Drawer is Base UI native (no vaul).

## 7. Known deviations, shortcuts and verification limits (2026-12-16)

* **Sidebar cookie removed.** The upstream `sidebar.tsx` writes `document.cookie = sidebar_state=...; max-age=7d` on every toggle. That contradicts "nothing is stored", so the write is removed (documented in the file's provenance header and in `packages/config/THIRD-PARTY.md`). The controlled (`open`/`onOpenChange`) and uncontrolled (`defaultOpen`) state API is unchanged; a test asserts that toggling writes no cookie. Persisting the state is a decision for the future application shell.
* **Sidebar keyboard shortcut (kept as upstream, documented 2026-12-17).** While a `SidebarProvider` is mounted, a `keydown` listener on `window` toggles the sidebar when `event.key === "b"` and Ctrl (Windows, Linux) or Cmd (macOS) is held, and calls `preventDefault()`, so the browser's own Ctrl/Cmd+B (for example the Firefox bookmarks sidebar) does nothing while it is mounted. The comparison is case-sensitive: with Shift or Caps Lock the key is `"B"` and nothing happens. It also fires while focus is in a text field. It is not registered in the application's central shortcut registry (`packages/app/src/state/shortcuts.ts`), so that registry's duplicate detection does not see it. Today the only `SidebarProvider` is the `/preview` example. Before a product sidebar ships, the application shell must either register the shortcut in the central registry or drop the listener; that is a WP-06I shell decision, not a component change.
* **Verification limits (updated 2026-12-17).** Verified by the coordinator in a visible real browser (`/preview`, light and dark, EN and TR, desktop pane width and 375 px, no horizontal overflow, no console errors from the current page load): Select, Dropdown Menu, Accordion, Collapsible, Command Palette, Combobox, Scroll Area and Sheet (2026-12-16); on 2026-12-17 Select by mouse (showcase Select and the header Language Select, the previously NOT_VERIFIED path), Resizable (pointer drag and arrow keys on the separator, focus ring visible), Drawer (pointer and Enter open, focus moves into the labelled dialog, Escape closes and returns focus), Hover Card (opens on hover, below the trigger), Carousel (next button and ArrowRight), Chart (all six showcase types, tooltip by pointer and by arrow keys on the focused chart, month and number formatting per locale) and Code Block (11 languages highlighted, copy with translated name and polite announcement, a long line scrolls horizontally in a focusable region, markup in a snippet stays text, no WebAssembly and no request to another origin). Still covered by jsdom and axe only: Navigation Menu, Menubar, Context Menu and the embedded Sidebar. No screen reader was used.
* **Chart findings (2026-12-17, official behaviour, not changed).** (a) The official `chart.tsx` hides the focus outline of the chart surface (`[&_.recharts-surface]:outline-hidden`): a keyboard user reaches the chart (`accessibilityLayer`, `role="application"`) and moves the tooltip with the arrow keys, but sees no focus ring. (b) The official neutral `--chart-1..5` are greys (identical in light and dark); `--chart-1` on a light card and `--chart-5` on a dark card have low contrast, and series are distinguished by shade only. (c) `ChartTooltipContent` formats values with `Number.prototype.toLocaleString()` (the browser locale, not the app locale); the showcase keeps tooltip values below 1,000 and formats labels itself. (d) With the base-vega CardContent (a flex column), the official `mx-auto aspect-square max-h-[…]` square charts collapse to zero width; the showcase adds `w-full max-w-[…]`. Decisions on (a) and (b) belong to the product design work (WP-06I), not to this adoption.

## 8. Code Block (adopted 2026-12-17)

`code-block` and its hook `use-highlighted-code` are ADOPTED_OFFICIAL (registry JSON SHA-256 `45cbfdcbf6832886b821988530aebc0b4964d2ac7f1b44dfa966170678d23262` and `3d9dce405d31b3ce7cd6517a42f11e3f144681b69b535eee5d7cde859eae8819`, retrieved 2026-12-17 and identical to the cached copies of 2026-12-16). Authorization: the Founder's scoped A2 approval of 2026-12-17 for `shiki` 4.6.1 and its 43 transitive packages, exclusively for this component (provenance and licences in `packages/config/THIRD-PARTY.md`).

* **Engine.** Upstream already uses `shiki/core` (`createHighlighterCore`) with the JavaScript RegExp engine (`createJavaScriptRegexEngine({ forgiving: true })`), so no WebAssembly and no `onig.wasm` is shipped and the CSP does not need `wasm-unsafe-eval`. This was verified: the shipped engine and grammar-loading code (`@shikijs/core`, `@shikijs/engine-javascript`, `@shikijs/vscode-textmate`, `oniguruma-to-es`, `regex*`) contains no `eval`, `new Function` or `WebAssembly` reference, and a production build that uses the component contains none either. All 11 languages tokenize with this engine (tests). No CSP is configured in the repository yet; the documented target (docs/M6-PRODUCT-AND-DISTRIBUTION-PLAN.md, strict CSP, no `unsafe-eval`) is compatible. Grammars and themes are bundled chunks (offline, no CDN). Token colours are applied with inline `style` custom properties (`--shiki-light`, `--shiki-dark`), so a future CSP must allow `style-src 'unsafe-inline'` for style attributes or a nonce-based equivalent for these attributes; this is the only CSP note.
* **Bounded, lazy languages.** Deviation from upstream in `src/lib/highlighter.tsx`: the language table is exactly JSON, Python, TypeScript, JavaScript, Rust, Bash (`shellscript`), PowerShell, TOML, YAML, SQL and Markdown. Upstream's css, diff, html, jsx and tsx entries are removed; rust, powershell and toml (aliases `rs`, `ps1`, `pwsh`) are added with the same pattern. Each grammar is a separate dynamic-import chunk loaded on first use; the two themes (`github-light`, `github-dark`) are dynamic imports too. `ansi` is the upstream built-in pseudo language without a grammar and was kept. Unknown languages return `null` and the hook renders plain text.
* **Own-property language lookup (2026-12-17).** `getLanguage` uses `Object.hasOwn` instead of upstream `in` and plain indexing, so names such as `constructor` or `__proto__` fall back to plain text instead of rejecting inside `loadLanguage` (found by the separate review; tested).
* **Additions beyond upstream.** `CodeBlockCopyButton` takes required `label` and `copiedLabel` props instead of the built-in English "Copy" and "Copied" (accessible name and polite announcement), like the other components of 2026-12-16 (section 6.1). Two read-only exports (`supportedLanguages`, `getLoadedLanguages`) for the bounded-registration test; `useHighlightedCode` is exported from the package index. Otherwise only the standard adaptations (section 6.1).
* **Untrusted text.** Upstream does not use `dangerouslySetInnerHTML`: Shiki returns tokens and React renders each token's text as a text node, so markup in the code is escaped by React. A test renders `<script>` and `<img onerror>` payloads for several languages and for an unknown language and asserts that no element is created and the text is shown verbatim.
* **Bundle.** Nothing from Shiki is in the application bundle while the component is unused (the JS bundle is byte-identical in size to the pre-adoption build; the CSS grows because Tailwind generates the component's utility classes from the package sources).

## 9. Chart (adopted 2026-12-17)

* **Chart (2026-12-17).** `chart.tsx` differs from the registry file only in the `cn` import path, the removed `"use client"` directive, prettier formatting and the provenance header. The registry item does not ship the `--chart-1..5` colour variables; they were added to `tokens.css` (light and dark) and mapped as `--color-chart-1..5` in `index.css` with the official shadcn neutral theme values. The tests use a local `ResizeObserver` shim because jsdom has no layout.
* **`ChartStyle` is a CSS sink (upstream behaviour).** `ChartStyle` writes the `ChartContainer` `id` and every `config` key and colour into a `<style>` element without escaping. Config keys, colours and ids must be developer-controlled constants; never build a chart config from memory content, user input or daemon data without mapping it to fixed keys first. The showcase uses static keys and `var(--chart-N)` values only.
* **Content Security Policy.** Besides the Code Block inline `style` attributes (section 8), `ChartStyle` emits a `<style>` element. A future CSP must allow it (a nonce or `style-src 'unsafe-inline'`); a nonce-only policy without passing the nonce would drop the `--color-*` variables and the charts would lose their colours. No CSP is configured yet.

## 10. Mandatory WP-06I product acceptance criteria (Founder decision, 2026-12-17)

The design system is accepted for internal development with the two documented compatibility exceptions (`command`, `sonner`). No further general component expansion or redesign is authorized. Before any product screen that uses these components is accepted, WP-06I must meet:

1. **Visible keyboard focus for charts.** A chart that can receive keyboard focus shows a visible focus indicator (the official `outline-hidden` on the chart surface must not leave keyboard users without one).
2. **Accessible chart colour contrast.** Series colours and their adjacent backgrounds meet WCAG 2.2 non-text contrast in light and dark themes, and series are not distinguished by shade alone.
3. **Textual or tabular alternatives for chart data.** Every product chart offers its data as text or as a table.
4. **Real screen-reader verification** of the applicable product screens before their product acceptance.

These are product-level changes; none of them is implemented in WP-06G or WP-06H.

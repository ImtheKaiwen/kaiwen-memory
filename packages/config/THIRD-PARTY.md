# Frontend third-party dependencies

Direct dependencies of the frontend workspace (`apps/*`, `packages/*`). Exact versions are pinned (shared ones through
the pnpm catalog in `pnpm-workspace.yaml`). Lifecycle scripts are disabled workspace-wide (`ignore-scripts=true` in
`.npmrc`, `allowBuilds` in `pnpm-workspace.yaml`); none of the packages below needs one: native binaries (esbuild,
rolldown/lightningcss/oxide if present) arrive as prebuilt optional platform packages. Versions were chosen to
satisfy Node 22.16 engines and the pnpm release-age cooldown (no release younger than one day was accepted).
Transitive dependencies are recorded in `pnpm-lock.yaml`.

Reconciled 2026-12-16 against the installed lockfile: every direct dependency declared by `apps/*`, `packages/*` and the root `package.json` appears below with the same exact version and the licence declared in its installed `package.json` (MIT, ISC, Apache-2.0; `axe-core` MPL-2.0, dev and test only). The TypeScript SDK's own direct dependencies (including `openapi-typescript`) are in `sdks/typescript/THIRD-PARTY.md`, the Python SDK's in `sdks/python/THIRD-PARTY.md`, the Rust crates' in `docs/licensing/THIRD-PARTY.md`. Transitive licences are not enumerated here; a distribution artefact needs a generated notice file (not yet produced).

`@kaiwen-technologies/*` packages are workspace-internal (Apache-2.0).

| Package                        | Version        | Licence    | Used by                        | Kind                                                                                                                                                                                                             |
| ------------------------------ | -------------- | ---------- | ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| react                          | 19.3.1         | MIT        | ui, i18n, api-client, app, web | runtime                                                                                                                                                                                                          |
| react-dom                      | 19.3.1         | MIT        | ui, app, web                   | runtime                                                                                                                                                                                                          |
| @tanstack/react-query          | 5.108.7        | MIT        | api-client, app                | runtime                                                                                                                                                                                                          |
| react-router                   | 7.18.7         | MIT        | app                            | runtime (react-router 8 needs Node >= 22.22)                                                                                                                                                                     |
| @base-ui/react                 | 1.9.0          | MIT        | ui                             | runtime; the only primitive foundation (no Radix)                                                                                                                                                                |
| lucide-react                   | 1.91.0         | ISC        | ui, app                        | runtime (icons)                                                                                                                                                                                                  |
| @tanstack/react-table          | 8.21.3         | MIT        | ui                             | runtime (v9 is too new for the cooldown and a major change)                                                                                                                                                      |
| @tanstack/react-virtual        | 3.14.34        | MIT        | ui                             | runtime (3.15.0 was inside the release-age cooldown)                                                                                                                                                             |
| tw-animate-css                 | 1.4.0          | MIT        | ui                             | build (CSS animation utilities used by the shadcn sources)                                                                                                                                                       |
| input-otp                      | 1.5.0          | MIT        | ui                             | runtime (official `input-otp` item; published 2026-08-18; 0 transitive packages; npm provenance attestation)                                                                                                     |
| embla-carousel-react           | 8.6.0          | MIT        | ui                             | runtime (official `carousel` item; published 2025-04-04; transitive embla-carousel 8.6.0 and embla-carousel-reactive-utils 8.6.0, both MIT)                                                                      |
| react-resizable-panels         | 4.27.2         | MIT        | ui                             | runtime (official `resizable` item; 4.27.2 published 2026-12-07, the newest release at least 7 days old on 2026-12-16; 4.27.3 and 4.27.4 were inside the cooldown; 0 transitive packages)                        |
| react-day-picker               | 10.0.2         | MIT        | ui                             | runtime (official `calendar` item; 10.0.2 published 2026-09-30, the newest release at least 7 days old; 10.0.3 published 2026-12-13 was inside the cooldown; transitive @date-fns/tz 1.5.0, MIT)                 |
| date-fns                       | 4.4.0          | MIT        | ui, app                        | runtime (calendar and date picker; published 2026-05-29; 0 transitive packages)                                                                                                                                  |
| @shadcn/react                  | 0.3.1          | MIT        | ui                             | runtime (official `message-scroller` and `questionnaire` items; first-party shadcn-ui/ui packages/react; published 2026-08-31; peer react >= 19; pre-1.0 API; 0 transitive packages; npm provenance attestation) |
| axe-core                       | 4.14.1         | MPL-2.0    | ui, app                        | dev, test only (not shipped)                                                                                                                                                                                     |
| i18next                        | 27.2.12        | MIT        | i18n                           | runtime                                                                                                                                                                                                          |
| react-i18next                  | 18.0.3         | MIT        | i18n                           | runtime                                                                                                                                                                                                          |
| clsx                           | 2.1.1          | MIT        | ui                             | runtime                                                                                                                                                                                                          |
| tailwind-merge                 | 3.7.3          | MIT        | ui                             | runtime                                                                                                                                                                                                          |
| class-variance-authority       | 0.7.1          | Apache-2.0 | ui                             | runtime                                                                                                                                                                                                          |
| vite                           | 7.3.8          | MIT        | web                            | build (same Vite major as vitest 3.2.7)                                                                                                                                                                          |
| @vitejs/plugin-react           | 5.2.0          | MIT        | web, config                    | build                                                                                                                                                                                                            |
| tailwindcss                    | 4.3.5          | MIT        | web                            | build                                                                                                                                                                                                            |
| @tailwindcss/vite              | 4.3.5          | MIT        | web                            | build                                                                                                                                                                                                            |
| typescript                     | 5.9.3          | Apache-2.0 | all                            | dev (same as the SDK)                                                                                                                                                                                            |
| vitest                         | 3.2.7          | MIT        | all                            | dev (same as the SDK)                                                                                                                                                                                            |
| jsdom                          | 29.1.1         | MIT        | all                            | dev (jsdom 31 needs Node >= 22.22)                                                                                                                                                                               |
| @testing-library/react         | 16.3.3         | MIT        | all                            | dev                                                                                                                                                                                                              |
| @testing-library/dom           | 10.4.2         | MIT        | all                            | dev (peer of the above)                                                                                                                                                                                          |
| @testing-library/user-event    | 14.6.15        | MIT        | all                            | dev                                                                                                                                                                                                              |
| @testing-library/jest-dom      | 6.10.0         | MIT        | all                            | dev (8.x requires vitest >= 5)                                                                                                                                                                                   |
| @types/react, @types/react-dom | 19.3.3, 19.3.0 | MIT        | all                            | dev                                                                                                                                                                                                              |
| @types/node                    | 22.20.8        | MIT        | config                         | dev                                                                                                                                                                                                              |
| eslint                         | 10.17.0        | MIT        | all                            | dev                                                                                                                                                                                                              |
| @eslint/js                     | 10.0.1         | MIT        | config                         | dev                                                                                                                                                                                                              |
| typescript-eslint              | 8.75.0         | MIT        | config                         | dev                                                                                                                                                                                                              |
| eslint-plugin-react-hooks      | 7.1.1          | MIT        | config                         | dev                                                                                                                                                                                                              |
| globals                        | 17.15.0        | MIT        | config                         | dev                                                                                                                                                                                                              |
| prettier                       | 3.10.2         | MIT        | root                           | dev                                                                                                                                                                                                              |

## Not installed, with reason

| Candidate                            | Decision                                                                                                                                                                                                                                    |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| cmdk                                 | Not installed: it depends on Radix packages (official base-vega `command` needs it). The command palette stays a documented custom composition (decision CP-1 in `docs/ui/COMPONENT-COVERAGE.md`) over official Dialog, InputGroup and Kbd. |
| sonner, next-themes                  | Not installed: the official Base UI `toast` component is used instead.                                                                                                                                                                      |
| Radix UI (`radix-ui`, `@radix-ui/*`) | Forbidden (lint rule and test).                                                                                                                                                                                                             |
| Zustand                              | Not installed: no shared client-state need exists yet (theme and locale use React context).                                                                                                                                                 |
| shadcn CLI                           | Not run. The official registry JSON (`https://ui.shadcn.com/r/styles/base-vega/<name>.json`, style `base-vega`) was read with HTTP GET and the sources transcribed with a provenance header.                                                |
| Storybook                            | Not installed (an in-app `/preview` showcase is used).                                                                                                                                                                                      |

## shadcn/ui sources in `packages/ui/src/components/ui`

Upstream: shadcn/ui (https://github.com/shadcn-ui/ui), style `base-vega` (Base UI variant), MIT licence, Copyright (c) 2023 shadcn.
Each file carries a provenance header. Differences from upstream are limited to: import paths, lucide-react icons in
place of the registry icon placeholder, removal of `"use client"`, prettier formatting, and replacing built-in English
defaults (close, previous, next, "more pages", toast close and notification-region names) by required props, plus
`role="link"` on the pagination anchor. Components: accordion, alert-dialog, badge, button, card, checkbox, dialog,
dropdown-menu, input, label, pagination, popover, progress, radio-group, scroll-area, select, separator, sheet,
skeleton, switch, table, tabs, textarea, toast, tooltip, plus (added 2026-12-15, no new npm dependency) alert, button-group, empty, field, input-group, kbd, spinner, toggle, toggle-group. The Spinner English `Loading` label is a required `aria-label` prop. See `docs/ui/COMPONENT-COVERAGE.md` for the audit and the shadcn-first policy.

**Dependency additions of 2026-12-16 (routine A0, exact pins):** the six packages above plus 3 transitive packages (embla-carousel, embla-carousel-reactive-utils, @date-fns/tz) were added with `pnpm add --save-exact` (ignore-scripts kept, frozen lockfile verified). The resolved graph was checked against the audit: no `@radix-ui/*`, no `cmdk`, no lifecycle scripts, no `requiresBuild` entry. Side effect of date-fns and @date-fns/tz: the lockfile now resolves the optional peers of `@base-ui/react` 1.9.0 and re-resolves a few build-tool entries (@babel/core, @babel/traverse). Not adopted for lack of approval: recharts (`chart`), shiki (`code-block`); blocked for compatibility: cmdk (`command`), sonner + next-themes (`sonner`).

**Official stylesheet (added 2026-12-16):** `packages/ui/src/styles/shadcn-tailwind.css` is the `dist/tailwind.css` of the npm package `shadcn@4.24.1` (MIT), which the base-vega style imports as `@import "shadcn/tailwind.css"`. Its content is unchanged from upstream (only a provenance header comment and prettier formatting were added). It supplies the custom variants (`data-open`, `data-closed`, `data-disabled`, `data-active`, `data-horizontal`, `data-vertical`, ...), the accordion keyframes and the `no-scrollbar` utility that the transcribed sources rely on. The file was fetched with HTTP GET (https://unpkg.com/shadcn@4.24.1/dist/tailwind.css) and committed as data; the `shadcn` package itself is NOT a dependency and was not installed or run. Added component: collapsible (2026-12-16, no npm dependency).

**Adopted official components: 60** (counted 2026-12-16 by listing `packages/ui/src/components/ui/*.tsx`; every one of the 60 files carries a provenance header): accordion, alert, alert-dialog, aspect-ratio, attachment, avatar, badge, breadcrumb, bubble, button, button-group, calendar, card, carousel, checkbox, collapsible, combobox, context-menu, dialog, direction, drawer, dropdown-menu, empty, field, hover-card, input, input-group, input-otp, item, kbd, label, marker, menubar, message, message-scroller, native-select, navigation-menu, pagination, popover, progress, questionnaire, radio-group, resizable, scroll-area, select, separator, sheet, sidebar, skeleton, slider, spinner, switch, table, tabs, textarea, toast, toggle, toggle-group, tooltip, trace. Differences from upstream are the adaptations listed above plus, for the 25 components added on 2026-12-16, required label props instead of built-in English strings (see `docs/ui/COMPONENT-COVERAGE.md` sections 6.1 and 7) and one behavioural deviation: `sidebar.tsx` no longer writes the upstream `sidebar_state` cookie (nothing is stored); its global Ctrl/Cmd+B shortcut is kept as upstream.

### shadcn/ui licence notice (MIT)

Every file in `packages/ui/src/components/ui` is derived from shadcn/ui and carries, in its header, the upstream licence and copyright line (`MIT licence, Copyright (c) 2023 shadcn`). The upstream sources themselves contain no per-file copyright header; the notice below is the upstream `LICENSE.md` of https://github.com/shadcn-ui/ui, verified verbatim on 2026-12-16 and reproduced because the licence requires the copyright and permission notice in all copies or substantial portions. It must be shipped with every future distribution artefact that contains these sources (a web build, a desktop bundle, a source or binary package); no such artefact exists yet and no release was created.

```
MIT License

Copyright (c) 2023 shadcn

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Distribution notices (requirement for future artefacts)

A distribution artefact (installer, desktop bundle, published web build, npm or PyPI package) must include: this shadcn/ui notice; the licence texts and copyright notices of the runtime dependencies listed above (MIT, ISC, Apache-2.0; `axe-core` MPL-2.0 is dev and test only and is not shipped); and the Rust notices of `docs/licensing/THIRD-PARTY.md` where binaries are shipped. None of this is generated yet. Nothing here is a release.

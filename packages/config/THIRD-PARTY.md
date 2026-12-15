# Frontend third-party dependencies

Direct dependencies of the frontend workspace (`apps/*`, `packages/*`). Exact versions are pinned (shared ones through
the pnpm catalog in `pnpm-workspace.yaml`). Lifecycle scripts are disabled workspace-wide (`ignore-scripts=true` in
`.npmrc`, `allowBuilds` in `pnpm-workspace.yaml`); none of the packages below needs one: native binaries (esbuild,
rolldown/lightningcss/oxide if present) arrive as prebuilt optional platform packages. Versions were chosen to
satisfy Node 22.16 engines and the pnpm release-age cooldown (no release younger than one day was accepted).
Transitive dependencies are recorded in `pnpm-lock.yaml`.

`@kaiwen-technologies/*` packages are workspace-internal (Apache-2.0).

| Package                        | Version        | Licence    | Used by                        | Kind                                                        |
| ------------------------------ | -------------- | ---------- | ------------------------------ | ----------------------------------------------------------- |
| react                          | 19.3.1         | MIT        | ui, i18n, api-client, app, web | runtime                                                     |
| react-dom                      | 19.3.1         | MIT        | ui, app, web                   | runtime                                                     |
| @tanstack/react-query          | 5.108.7        | MIT        | api-client, app                | runtime                                                     |
| react-router                   | 7.18.7         | MIT        | app                            | runtime (react-router 8 needs Node >= 22.22)                |
| @base-ui/react                 | 1.9.0          | MIT        | ui                             | runtime; the only primitive foundation (no Radix)           |
| lucide-react                   | 1.91.0         | ISC        | ui, app                        | runtime (icons)                                             |
| @tanstack/react-table          | 8.21.3         | MIT        | ui                             | runtime (v9 is too new for the cooldown and a major change) |
| @tanstack/react-virtual        | 3.14.34        | MIT        | ui                             | runtime (3.15.0 was inside the release-age cooldown)        |
| tw-animate-css                 | 1.4.0          | MIT        | ui                             | build (CSS animation utilities used by the shadcn sources)  |
| axe-core                       | 4.14.1         | MPL-2.0    | ui, app                        | dev, test only (not shipped)                                |
| i18next                        | 27.2.12        | MIT        | i18n                           | runtime                                                     |
| react-i18next                  | 18.0.3         | MIT        | i18n                           | runtime                                                     |
| clsx                           | 2.1.1          | MIT        | ui                             | runtime                                                     |
| tailwind-merge                 | 3.7.3          | MIT        | ui                             | runtime                                                     |
| class-variance-authority       | 0.7.1          | Apache-2.0 | ui                             | runtime                                                     |
| vite                           | 7.3.8          | MIT        | web                            | build (same Vite major as vitest 3.2.7)                     |
| @vitejs/plugin-react           | 5.2.0          | MIT        | web, config                    | build                                                       |
| tailwindcss                    | 4.3.5          | MIT        | web                            | build                                                       |
| @tailwindcss/vite              | 4.3.5          | MIT        | web                            | build                                                       |
| typescript                     | 5.9.3          | Apache-2.0 | all                            | dev (same as the SDK)                                       |
| vitest                         | 3.2.7          | MIT        | all                            | dev (same as the SDK)                                       |
| jsdom                          | 29.1.1         | MIT        | all                            | dev (jsdom 31 needs Node >= 22.22)                          |
| @testing-library/react         | 16.3.3         | MIT        | all                            | dev                                                         |
| @testing-library/dom           | 10.4.2         | MIT        | all                            | dev (peer of the above)                                     |
| @testing-library/user-event    | 14.6.15        | MIT        | all                            | dev                                                         |
| @testing-library/jest-dom      | 6.10.0         | MIT        | all                            | dev (8.x requires vitest >= 5)                              |
| @types/react, @types/react-dom | 19.3.3, 19.3.0 | MIT        | all                            | dev                                                         |
| @types/node                    | 22.20.8        | MIT        | config                         | dev                                                         |
| eslint                         | 10.17.0        | MIT        | all                            | dev                                                         |
| @eslint/js                     | 10.0.1         | MIT        | config                         | dev                                                         |
| typescript-eslint              | 8.75.0         | MIT        | config                         | dev                                                         |
| eslint-plugin-react-hooks      | 7.1.1          | MIT        | config                         | dev                                                         |
| globals                        | 17.15.0        | MIT        | config                         | dev                                                         |
| prettier                       | 3.10.2         | MIT        | root                           | dev                                                         |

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

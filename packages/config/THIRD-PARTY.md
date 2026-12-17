# Frontend third-party dependencies

Direct dependencies of the frontend workspace (`apps/*`, `packages/*`). Exact versions are pinned (shared ones through
the pnpm catalog in `pnpm-workspace.yaml`). Lifecycle scripts are disabled workspace-wide (`ignore-scripts=true` in
`.npmrc`, `allowBuilds` in `pnpm-workspace.yaml`); none of the packages below needs one: native binaries (esbuild,
rolldown/lightningcss/oxide if present) arrive as prebuilt optional platform packages. Versions were chosen to
satisfy Node 22.16 engines and the pnpm release-age cooldown (no release younger than one day was accepted).
Transitive dependencies are recorded in `pnpm-lock.yaml`.

`@kaiwen-technologies/*` packages are workspace-internal (Apache-2.0).

| Package | Version | Licence | Used by | Kind |
| --- | --- | --- | --- | --- |
| react | 19.3.1 | MIT | ui, i18n, api-client, app, web | runtime |
| react-dom | 19.3.1 | MIT | ui, app, web | runtime |
| @tanstack/react-query | 5.108.7 | MIT | api-client, app | runtime |
| react-router | 7.18.7 | MIT | app | runtime (react-router 8 needs Node >= 22.22) |
| clsx | 2.1.1 | MIT | ui | runtime |
| tailwind-merge | 3.7.3 | MIT | ui | runtime |
| class-variance-authority | 0.7.1 | Apache-2.0 | ui | runtime |
| vite | 7.3.8 | MIT | web | build (vitest 4.1.12 accepts Vite 6, 7 or 8; kept at 7.3.8) |
| @vitejs/plugin-react | 5.2.0 | MIT | web, config | build |
| tailwindcss | 4.3.5 | MIT | web | build |
| @tailwindcss/vite | 4.3.5 | MIT | web | build |
| typescript | 5.9.3 | Apache-2.0 | all | dev (same as the SDK) |
| vitest | 4.1.12 | MIT | all | dev (same as the SDK; 3.2.7 → 4.1.12 on 2026-12-17, security remediation under the Founder's scoped A2: tinypool advisories GHSA-5gmw-xhrv-c9v3 and GHSA-85c8-ppgw-ccpr, @vitest/mocker GHSA-82fw-gwwq-j7x9, GHSA-qxg6-89mg-rqv8 and GHSA-xp26-3454-mjgp; details in sdks/typescript/THIRD-PARTY.md) |
| jsdom | 29.1.1 | MIT | all | dev (jsdom 31 needs Node >= 22.22) |
| @testing-library/react | 16.3.3 | MIT | all | dev |
| @testing-library/dom | 10.4.2 | MIT | all | dev (peer of the above) |
| @testing-library/user-event | 14.6.15 | MIT | all | dev |
| @testing-library/jest-dom | 6.10.0 | MIT | all | dev (8.x requires vitest >= 5) |
| @types/react, @types/react-dom | 19.3.3, 19.3.0 | MIT | all | dev |
| @types/node | 22.20.8 | MIT | config | dev |
| eslint | 10.17.0 | MIT | all | dev |
| @eslint/js | 10.0.1 | MIT | config | dev |
| typescript-eslint | 8.75.0 | MIT | config | dev |
| eslint-plugin-react-hooks | 7.1.1 | MIT | config | dev |
| globals | 17.15.0 | MIT | config | dev |
| prettier | 3.10.2 | MIT | root | dev |

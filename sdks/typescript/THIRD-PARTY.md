# Third-party software

Status: experimental, unreleased (`0.1.0-dev.0`). Nothing here is published.

## Runtime dependencies of the published package

**None.** `dependencies` is empty; the tarball (56 files in the 0.1.0-dev.0 `pack:tarball` output) contains only compiled SDK code (`dist/`), `package.json`, `LICENSE`, `README.md` and this file.
The SDK uses Node.js built-ins only (`fetch`, `node:crypto`, `node:util`, `node:fs/promises`, `AbortSignal`).

`@types/node` is an optional peer dependency: TypeScript consumers need it for the `.d.ts` files (`peerDependenciesMeta.optional`).

### Decision: openapi-fetch is not used

The approved architecture allowed openapi-fetch 0.17.x "if it fits". It does not add enough here: retry, idempotency-key reuse,
unknown-outcome mapping, loopback policy and credential redaction all need control of the whole request lifecycle, and the typed
paths it provides are already available from the generated `paths`/`components` types. Using built-in `fetch` behind a small
`Transport` interface keeps the runtime dependency count at zero.

## Direct development dependencies (exact versions, pinned in package.json)

Identity verified against `https://registry.npmjs.org/` with `npm view` on 2026-12-15 (name, version, licence, repository, integrity);
the lockfile (`pnpm-lock.yaml`) pins the integrity hashes.

| Package | Version | Licence | Repository | Role |
| --- | --- | --- | --- | --- |
| openapi-typescript | 7.13.0 | MIT | github.com/openapi-ts/openapi-typescript | generates `src/generated/schema.ts` from `contracts/openapi.json` |
| typescript | 5.9.3 | Apache-2.0 | github.com/microsoft/TypeScript | typecheck and build (`^5.x` is the peer range of openapi-typescript 7.13) |
| vitest | 4.1.12 | MIT | github.com/vitest-dev/vitest | test runner (4.1.12 since 2026-12-17: security remediation, see below) |
| @types/node | 22.20.8 | MIT | github.com/DefinitelyTyped/DefinitelyTyped | Node typings (22.x line, matching the tested Node) |

Newer majors exist (typescript 7.0.2, vitest 5.x) and were deliberately not adopted: openapi-typescript 7.13 declares `typescript ^5.x`.

## Lifecycle scripts

Dependency lifecycle scripts are disabled: `.npmrc` sets `ignore-scripts=true` and `pnpm-workspace.yaml` sets `allowBuilds: esbuild: false`.
Exactly one installed package declares an install-time script: **esbuild 0.28.2** (`postinstall: node install.js`, an optional
binary validation; its platform binary ships as a prebuilt optional package, so tests, typecheck and build work without running it).
No other installed package declares `preinstall`, `install` or `postinstall`.

## Security remediation: Vitest 3.2.7 → 4.1.12 (2026-12-17)

Founder scoped A2 authorization of 2026-12-17 (Vitest, its companion packages and necessary transitive changes only).
`pnpm audit` on 3.2.7 reported GHSA-5gmw-xhrv-c9v3 and GHSA-85c8-ppgw-ccpr (tinypool ≤ 2.1.0 / < 2.1.2, critical,
prototype-pollution gadgets) and GHSA-82fw-gwwq-j7x9 (vitest and @vitest/mocker ≥ 2.1.0 < 4.1.11, moderate). 4.1.11 was not
enough: OSV lists GHSA-qxg6-89mg-rqv8 (@vitest/mocker ≥ 2.1.0-beta.7 < 4.1.12, also affecting 3.2.7) and GHSA-xp26-3454-mjgp
(@vitest/mocker ≥ 4.1.11 < 4.1.12) against it. 4.1.12 (published 2026-10-15) is the smallest release with none of them; Vitest 4
no longer depends on tinypool or vite-node. vite stays 7.3.8. Removed from the lockfile: tinypool, vite-node, cac, check-error,
deep-eql, js-tokens 9, loupe, pathval, strip-literal, tinyspy and the 3.2.7 companions; added: the 4.1.12 companions,
chai 6.3.0, es-module-lexer 2.3.2, std-env 4.3.0, tinyexec 1.5.1, tinyrainbow 3.2.1, obug 2.2.1, convert-source-map 2.0.0,
@standard-schema/spec 1.1.0 (all MIT, none younger than 7 days, none with an install-time script, no OSV advisory).
`pnpm audit` after the upgrade: no known vulnerabilities. No test configuration change was needed (projects were already used).

## Full installed development tree (this platform)

Read from the installed packages after `pnpm install` on Windows x64 (platform-specific optional binaries of other platforms are
in the lockfile but not installed here). Licences are as declared in each package.json.

| Package | Version | Licence | Install-time script |
| --- | --- | --- | --- |
| @babel/code-frame | 7.29.17 | MIT | none |
| @babel/helper-validator-identifier | 7.29.17 | MIT | none |
| @esbuild/win32-x64 | 0.28.2 | MIT | none |
| @jridgewell/sourcemap-codec | 1.6.0 | MIT | none |
| @redocly/ajv | 8.11.2 | MIT | none |
| @redocly/config | 0.22.0 | MIT | none |
| @redocly/openapi-core | 1.34.25 | MIT | none |
| @rollup/rollup-win32-x64-gnu | 4.71.0 | MIT | none |
| @rollup/rollup-win32-x64-msvc | 4.71.0 | MIT | none |
| @standard-schema/spec | 1.1.0 | MIT | none |
| @types/chai | 5.2.3 | MIT | none |
| @types/deep-eql | 4.0.2 | MIT | none |
| @types/estree | 1.0.11 | MIT | none |
| @types/node | 22.20.8 | MIT | none |
| @vitest/expect | 4.1.12 | MIT | none |
| @vitest/mocker | 4.1.12 | MIT | none |
| @vitest/pretty-format | 4.1.12 | MIT | none |
| @vitest/runner | 4.1.12 | MIT | none |
| @vitest/snapshot | 4.1.12 | MIT | none |
| @vitest/spy | 4.1.12 | MIT | none |
| @vitest/utils | 4.1.12 | MIT | none |
| agent-base | 7.1.4 | MIT | none |
| ansi-colors | 4.1.3 | MIT | none |
| argparse | 2.0.1 | Python-2.0 | none |
| assertion-error | 2.0.1 | MIT | none |
| balanced-match | 1.0.2 | MIT | none |
| brace-expansion | 2.1.8 | MIT | none |
| chai | 6.3.0 | MIT | none |
| change-case | 5.4.4 | MIT | none |
| colorette | 1.4.0 | MIT | none |
| convert-source-map | 2.0.0 | MIT | none |
| debug | 4.4.3 | MIT | none |
| es-module-lexer | 2.3.2 | MIT | none |
| esbuild | 0.28.2 | MIT | postinstall |
| estree-walker | 3.0.3 | MIT | none |
| expect-type | 1.4.0 | Apache-2.0 | none |
| fast-deep-equal | 3.1.3 | MIT | none |
| fdir | 6.5.0 | MIT | none |
| https-proxy-agent | 7.0.6 | MIT | none |
| index-to-position | 1.2.0 | MIT | none |
| js-levenshtein | 1.1.6 | MIT | none |
| js-tokens | 4.0.0 | MIT | none |
| js-yaml | 4.3.3 | MIT | none |
| json-schema-traverse | 1.0.0 | MIT | none |
| magic-string | 0.30.21 | MIT | none |
| minimatch | 5.1.9 | ISC | none |
| ms | 2.1.3 | MIT | none |
| nanoid | 3.3.20 | MIT | none |
| obug | 2.2.1 | MIT | none |
| openapi-typescript | 7.13.0 | MIT | none |
| parse-json | 8.3.0 | MIT | none |
| pathe | 2.0.3 | MIT | none |
| picocolors | 1.1.1 | ISC | none |
| picomatch | 4.0.7 | MIT | none |
| pluralize | 8.0.0 | MIT | none |
| postcss | 8.5.35 | MIT | none |
| require-from-string | 2.0.2 | MIT | none |
| rollup | 4.71.0 | MIT | none |
| siginfo | 2.0.0 | ISC | none |
| source-map-js | 1.3.0 | BSD-3-Clause | none |
| stackback | 0.0.2 | MIT | none |
| std-env | 4.3.0 | MIT | none |
| supports-color | 10.2.2 | MIT | none |
| tinybench | 2.9.0 | MIT | none |
| tinyexec | 1.5.1 | MIT | none |
| tinyglobby | 0.2.17 | MIT | none |
| tinyrainbow | 3.2.1 | MIT | none |
| type-fest | 4.41.0 | (MIT OR CC0-1.0) | none |
| typescript | 5.9.3 | Apache-2.0 | none |
| undici-types | 6.21.0 | MIT | none |
| uri-js-replace | 1.0.3 | MIT | none |
| vite | 7.3.8 | MIT | none |
| vitest | 4.1.12 | MIT | none |
| why-is-node-running | 2.3.0 | MIT | none |
| yaml-ast-parser | 0.0.43 | Apache-2.0 | none |
| yargs-parser | 21.1.1 | ISC | none |

Development-only tools (never distributed in the tarball): `argparse` 2.0.1 is `Python-2.0` licensed and `type-fest` 4.41.0 is `(MIT OR CC0-1.0)`; both are transitive dependencies of the generator.

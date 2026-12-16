// Fails when internal showcase (/preview) code or strings appear in the production bundle (apps/web/dist).
// Run through `pnpm run fe:check-bundle` (builds first). No dependencies.
import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const dist = join(root, 'apps', 'web', 'dist');

/** Strings that exist only in the internal showcase code or its catalog entries. */
export const SHOWCASE_MARKERS = [
  'data-section-heading', // every showcase section heading
  'kaiwen-showcase-sentinel', // constant exported by the showcase page
  'Everything on this page is synthetic', // showcase catalogue (English); lazily registered with the page
  'Bu sayfadaki her şey sentetik', // showcase catalogue (Turkish)
];
/** Chunk or asset file names that belong to the showcase. */
export const SHOWCASE_FILE_PATTERN = /preview|showcase/i;

function* walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* walk(p);
    else yield p;
  }
}

export function findShowcaseLeaks(distDir, markers = SHOWCASE_MARKERS) {
  const leaks = [];
  for (const file of walk(distDir)) {
    const rel = relative(distDir, file);
    if (SHOWCASE_FILE_PATTERN.test(rel)) leaks.push(`${rel}: file name matches the showcase`);
    if (!/\.(js|mjs|css|html|json|map)$/.test(file)) continue;
    const text = readFileSync(file, 'utf8');
    for (const m of markers) if (text.includes(m)) leaks.push(`${rel}: contains "${m}"`);
  }
  return leaks;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  if (!existsSync(dist)) {
    console.error(`check-bundle: ${dist} does not exist; run \`pnpm run fe:build\` first`);
    process.exit(2);
  }
  const leaks = findShowcaseLeaks(dist);
  if (leaks.length > 0) {
    console.error('check-bundle: showcase code or strings found in the production bundle:');
    for (const l of leaks) console.error(`  ${l}`);
    process.exit(1);
  }
  console.log(`check-bundle: OK, no showcase markers in ${relative(root, dist)}`);
}

// Installs the packed tarball into a FRESH consumer project (temp dir, no registry access needed: the package has
// no runtime dependencies), then runs (a) a plain .mjs import smoke test and (b) a TypeScript typecheck.
import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, readdirSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const tgzName = readdirSync(root).find((f) => f.endsWith('.tgz'));
if (!tgzName) throw new Error('no tarball: run `pnpm run pack:tarball` first');
const tgz = join(root, tgzName);
const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
const shell = process.platform === 'win32';

const dir = mkdtempSync(join(tmpdir(), 'kaiwen-sdk-consumer-'));
try {
  writeFileSync(join(dir, 'package.json'), JSON.stringify({ name: 'consumer-smoke', private: true, type: 'module' }));
  execFileSync(npm, ['install', tgz, '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--no-package-lock'], { cwd: dir, stdio: 'inherit', shell });

  // (a) plain JavaScript
  cpSync(join(root, 'test', 'consumer', 'smoke.mjs'), join(dir, 'smoke.mjs'));
  execFileSync(process.execPath, ['smoke.mjs'], { cwd: dir, stdio: 'inherit' });

  // (b) TypeScript consumer typecheck, using the SDK workspace's TypeScript and @types/node (not installed in the consumer)
  const tsc = join(root, 'node_modules', 'typescript', 'bin', 'tsc');
  const typeRoots = join(root, 'node_modules', '@types');
  if (!existsSync(tsc) || !existsSync(typeRoots)) throw new Error('run pnpm install first');
  cpSync(join(root, 'test', 'consumer', 'typecheck.ts'), join(dir, 'typecheck.ts'));
  writeFileSync(
    join(dir, 'tsconfig.json'),
    JSON.stringify({
      compilerOptions: { target: 'ES2022', module: 'NodeNext', moduleResolution: 'NodeNext', strict: true, noEmit: true, skipLibCheck: false, types: ['node'], typeRoots: [typeRoots], verbatimModuleSyntax: true },
      include: ['typecheck.ts'],
    }),
  );
  execFileSync(process.execPath, [tsc, '-p', 'tsconfig.json'], { cwd: dir, stdio: 'inherit' });
  console.log('consumer typecheck: OK (including the @ts-expect-error guards)');
} finally {
  rmSync(dir, { recursive: true, force: true });
}

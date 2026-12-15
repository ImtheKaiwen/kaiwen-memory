// Builds and packs the SDK; prints the tarball path, its SHA-256 and its file list.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const pnpm = process.platform === 'win32' ? 'pnpm.cmd' : 'pnpm';
const sh = { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], shell: process.platform === 'win32' };
for (const f of readdirSync(root)) if (f.endsWith('.tgz')) rmSync(join(root, f));
execFileSync(pnpm, ['run', 'build'], sh);
execFileSync(pnpm, ['pack'], sh);
const tgz = readdirSync(root).filter((f) => f.endsWith('.tgz'));
if (tgz.length !== 1) throw new Error(`expected exactly one tarball, found ${tgz.length}`);
const file = join(root, tgz[0]);
console.log(`tarball: ${file}`);
console.log(`sha256:  ${createHash('sha256').update(readFileSync(file)).digest('hex')}`);

import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const NS = '@kaiwen-technologies/';
const root = join(__dirname, '..', '..', '..');
const read = (p: string) => JSON.parse(readFileSync(join(root, p, 'package.json'), 'utf8'));
const internal = (p: string): string[] => {
  const j = read(p);
  return Object.keys({ ...j.dependencies, ...j.devDependencies, ...j.peerDependencies })
    .filter((n) => n.startsWith(NS))
    .map((n) => n.slice(NS.length));
};

/** Allowed internal dependencies (runtime and dev) per workspace package. */
const ALLOWED: Record<string, string[]> = {
  'apps/web': ['app', 'ui', 'platform', 'config'],
  'packages/app': ['ui', 'i18n', 'platform', 'api-client', 'memory', 'config'],
  'packages/ui': ['config'],
  'packages/i18n': ['config'],
  'packages/platform': ['config'],
  'packages/api-client': ['platform', 'memory', 'config'],
  'packages/config': [],
};

describe('workspace dependency direction', () => {
  for (const [pkg, allowed] of Object.entries(ALLOWED)) {
    it(`${pkg} depends only on ${allowed.join(', ') || 'nothing'}`, () => {
      expect(internal(pkg).filter((d) => !allowed.includes(d))).toEqual([]);
    });
  }

  it('every frontend package is covered by this test', () => {
    const found = [
      ...readdirSync(join(root, 'packages')).map((d) => `packages/${d}`),
      ...readdirSync(join(root, 'apps')).map((d) => `apps/${d}`),
    ];
    expect(found.sort()).toEqual(Object.keys(ALLOWED).sort());
  });

  it('no package depends on Radix or cmdk (Base UI is the only primitive foundation)', () => {
    for (const pkg of Object.keys(ALLOWED)) {
      const j = read(pkg);
      const all = Object.keys({ ...j.dependencies, ...j.devDependencies });
      expect(
        all.filter((n) => n.startsWith('@radix-ui/') || n === 'radix-ui' || n === 'cmdk'),
      ).toEqual([]);
    }
  });
});

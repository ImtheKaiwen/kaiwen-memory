import { join } from 'node:path';
import { ESLint } from 'eslint';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..', '..', '..');

async function lint(pkg: string, code: string) {
  const cwd = join(root, pkg);
  const eslint = new ESLint({
    cwd,
    overrideConfig: { languageOptions: { parserOptions: { tsconfigRootDir: cwd } } },
  });
  const [result] = await eslint.lintText(code, { filePath: join(cwd, 'src', 'probe.ts') });
  return result!.messages.map((m) => `${m.ruleId}: ${m.message}`);
}

const BROWSER_PACKAGES = [
  'packages/ui',
  'packages/app',
  'packages/i18n',
  'packages/platform',
  'packages/api-client',
  'apps/web',
];

describe('SDK runtime must not enter browser code (lint)', () => {
  it.each(BROWSER_PACKAGES)('%s: a value import of the SDK is an error', async (pkg) => {
    for (const code of [
      "import { KaiwenMemory } from '@kaiwen-technologies/memory';\nexport const x = KaiwenMemory;\n",
      "import * as sdk from '@kaiwen-technologies/memory';\nexport const x = sdk;\n",
      "export { KaiwenMemory } from '@kaiwen-technologies/memory';\n",
    ]) {
      const messages = await lint(pkg, code);
      expect(messages.join('\n'), code).toMatch(/no-restricted-imports.*SDK runtime is Node-only/);
    }
  });

  it.each(BROWSER_PACKAGES)('%s: type-only imports of the SDK are allowed', async (pkg) => {
    for (const code of [
      "import type { Memory } from '@kaiwen-technologies/memory';\nexport type M = Memory;\n",
      "import { type Memory } from '@kaiwen-technologies/memory';\nexport type M = Memory;\n",
      "export type { Memory } from '@kaiwen-technologies/memory';\n",
    ]) {
      const messages = await lint(pkg, code);
      expect(
        messages.filter((m) => m.includes('no-restricted-imports')),
        code,
      ).toEqual([]);
    }
  });

  it('the layer rules still apply', async () => {
    const messages = await lint(
      'packages/ui',
      "import { App } from '@kaiwen-technologies/app';\nexport const x = App;\n",
    );
    expect(messages.join('\n')).toMatch(/dependency direction/);
  });
});

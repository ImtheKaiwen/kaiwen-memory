// @vitest-environment node
import { fileURLToPath } from 'node:url';
import { build, type Rollup } from 'vite';
import { afterEach, describe, expect, it } from 'vitest';

const root = fileURLToPath(new URL('..', import.meta.url));

/** Strings that exist only in the Node-only SDK runtime; none may reach a browser bundle. */
const SDK_RUNTIME_MARKERS = [
  '@kaiwen-technologies/memory', // SDK_NAME (user-agent)
  'KaiwenSdkError',
  'NodeFetchTransport',
  'UnsupportedEnvironmentError',
  'node:crypto',
  'node:fs',
  'node:net',
  'node:http',
];

async function bundle(previewFlag: string | undefined): Promise<{ file: string; code: string }[]> {
  if (previewFlag === undefined) delete process.env.VITE_KAIWEN_PREVIEW;
  else process.env.VITE_KAIWEN_PREVIEW = previewFlag;
  const previousNodeEnv = process.env.NODE_ENV;
  process.env.NODE_ENV = 'production'; // vitest sets 'test', which would make import.meta.env.DEV true
  let result: Rollup.RollupOutput | Rollup.RollupOutput[];
  try {
    result = (await build({
      root,
      mode: 'production',
      logLevel: 'silent',
      build: { write: false, outDir: 'dist-test-unused', emptyOutDir: false },
    })) as Rollup.RollupOutput | Rollup.RollupOutput[];
  } finally {
    process.env.NODE_ENV = previousNodeEnv;
  }
  const outputs = Array.isArray(result) ? result : [result];
  return outputs
    .flatMap((o) => o.output)
    .filter((o): o is Rollup.OutputChunk => o.type === 'chunk')
    .map((c) => ({ file: c.fileName, code: c.code }));
}

afterEach(() => {
  delete process.env.VITE_KAIWEN_PREVIEW;
});

describe('production bundle', () => {
  it('contains no SDK runtime marker (default build and with the preview included)', async () => {
    for (const flag of [undefined, '1']) {
      const chunks = await bundle(flag);
      expect(chunks.length).toBeGreaterThan(0);
      for (const { file, code } of chunks) {
        for (const marker of SDK_RUNTIME_MARKERS) {
          expect(
            code.includes(marker),
            `${file} (preview=${flag ?? 'unset'}) contains "${marker}"`,
          ).toBe(false);
        }
      }
    }
  }, 180_000);

  it('excludes the preview page unless VITE_KAIWEN_PREVIEW=1', async () => {
    const without = await bundle(undefined);
    expect(without.some((c) => c.code.includes('data-section-heading'))).toBe(false);
    expect(without.some((c) => /PreviewPage/.test(c.file))).toBe(false);
    const withPreview = await bundle('1');
    expect(withPreview.some((c) => c.code.includes('data-section-heading'))).toBe(true);
    expect(withPreview.some((c) => /PreviewPage/.test(c.file))).toBe(true);
  }, 180_000);
});

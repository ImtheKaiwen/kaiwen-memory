import { afterAll, describe, expect, it } from 'vitest';
import { ConformanceRun, KNOWN_CODES, codesNamedBy, loadCases } from '../helpers/conformance.js';
import { startDaemon, type Daemon } from '../helpers/daemon.js';

const cases = loadCases();
const started: Daemon[] = [];
afterAll(() => {
  for (const d of started) d.dispose();
});

describe('shared conformance cases through the SDK pipeline (real daemon)', () => {
  it('finds all thirteen cases in the shared format', () => {
    expect(cases.map((c) => c.id)).toHaveLength(13);
    for (const c of cases) {
      expect(c.format).toBe('kaiwen-conformance/1');
      for (const code of codesNamedBy(c)) expect(KNOWN_CODES.has(code), `${c.id}: ${code}`).toBe(true);
    }
  });

  for (const c of cases) {
    it(`${c.id}: ${c.covers.join(', ')}`, async () => {
      const d = await startDaemon(); // a fresh synthetic vault per case
      started.push(d);
      try {
        const run = new ConformanceRun(d);
        for (const [i, step] of c.steps.entries()) {
          try {
            await run.runStep(step);
          } catch (e) {
            throw new Error(`case ${c.id} step ${i + 1} (${step.action ?? `${step.method} ${step.path}`}): ${(e as Error).message}`);
          }
        }
        expect(run.operationsSeen.size).toBeGreaterThanOrEqual(0);
      } finally {
        d.dispose();
      }
    });
  }
});

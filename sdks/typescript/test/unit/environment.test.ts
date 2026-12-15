import { describe, expect, it } from 'vitest';
import { assertSupportedEnvironment, detectUnsupportedEnvironment } from '../../src/environment.js';
import { UnsupportedEnvironmentError } from '../../src/index.js';

describe('browser-like environment refusal (unit)', () => {
  it('node is supported', () => {
    expect(detectUnsupportedEnvironment()).toBeUndefined();
  });
  it('refuses a browser window, a worker, React Native and an Electron renderer', () => {
    expect(detectUnsupportedEnvironment({ window: {}, document: {} })).toMatch(/browser/);
    expect(detectUnsupportedEnvironment({ WorkerGlobalScope: class {}, importScripts: () => {} })).toMatch(/worker/);
    expect(detectUnsupportedEnvironment({ navigator: { product: 'ReactNative' } })).toMatch(/React Native/);
    expect(detectUnsupportedEnvironment({ process: { type: 'renderer' } })).toMatch(/Electron/);
    expect(() => assertSupportedEnvironment({ window: {}, document: {} })).toThrow(UnsupportedEnvironmentError);
  });
  it('the constructor refuses when window and document exist', async () => {
    const g = globalThis as any;
    g.window = {};
    g.document = {};
    try {
      const { KaiwenMemory } = await import('../../src/index.js');
      expect(() => new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_x' })).toThrow(UnsupportedEnvironmentError);
    } finally {
      delete g.window;
      delete g.document;
    }
  });
});

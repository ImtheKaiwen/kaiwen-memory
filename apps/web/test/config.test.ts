// @vitest-environment node
import { describe, expect, it } from 'vitest';
import config from '../vite.config';

describe('vite config', () => {
  it('binds the dev server to loopback with a strict port', () => {
    expect(config.server?.host).toBe('127.0.0.1');
    expect(config.server?.strictPort).toBe(true);
    expect(config.preview?.host).toBe('127.0.0.1');
  });
});

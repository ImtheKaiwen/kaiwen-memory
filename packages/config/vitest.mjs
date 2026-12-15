import { fileURLToPath } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig, mergeConfig } from 'vitest/config';

const setup = fileURLToPath(new URL('./vitest.setup.ts', import.meta.url));

/** Shared vitest configuration: jsdom, jest-dom matchers, jsdom shims for overlay primitives. */
export function createVitestConfig(overrides = {}) {
  return mergeConfig(
    defineConfig({
      plugins: [react()],
      test: {
        environment: 'jsdom',
        setupFiles: [setup],
        globals: false,
        passWithNoTests: true,
        css: false,
        restoreMocks: true,
        // several packages run their jsdom suites at once; lazy route chunks can take seconds to transform
        testTimeout: 20_000,
      },
    }),
    defineConfig(overrides),
  );
}

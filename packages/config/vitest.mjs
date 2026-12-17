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
        // Vitest 4 runs jsdom suites through the Vite module runner (vite-node is gone) and transforms large ESM
        // dependencies (lucide-react, recharts, shiki) file by file on first import. Pre-bundling them with the client
        // dependency optimizer keeps a cold lazy route import within the test wait limits instead of raising them.
        deps: { optimizer: { client: { enabled: true } } },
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

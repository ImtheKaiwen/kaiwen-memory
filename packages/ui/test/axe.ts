import axe from 'axe-core';
import { expect } from 'vitest';

/**
 * Runs axe-core on a DOM subtree. Colour contrast cannot be computed in jsdom (no layout, no CSS cascade), so
 * that rule is disabled here and the token pairs are verified arithmetically in tokens.test.ts instead.
 */
export async function expectNoA11yViolations(root: Element = document.body) {
  const result = await axe.run(root, {
    rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
  });
  const summary = result.violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).join(' | ')})`,
  );
  expect(summary).toEqual([]);
}

export function setTheme(theme: 'light' | 'dark') {
  document.documentElement.classList.toggle('dark', theme === 'dark');
}

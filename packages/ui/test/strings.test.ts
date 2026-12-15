import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Reusable components take user-facing text through props. This test scans the sources for JSX text nodes and
 * literal accessible-text attributes. Text that is allowed is listed explicitly (punctuation and symbols only).
 */
const root = join(__dirname, '../src/components');
function files(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? files(p) : p.endsWith('.tsx') ? [p] : [];
  });
}

const ATTRS = /\b(aria-label|placeholder|title|alt|aria-description)="([^"{}]+)"/g;
const JSX_TEXT = />\s*([A-Za-z][A-Za-z' ,.!?-]*[A-Za-z.!?])\s*</g;

describe('no hard-coded user-facing strings in reusable components', () => {
  for (const file of files(root)) {
    const name = file.slice(root.length + 1);
    it(name, () => {
      const src = readFileSync(file, 'utf8')
        .replace(/\/\*[\s\S]*?\*\//g, '')
        .replace(/^\s*\/\/.*$/gm, '');
      const attrs = [...src.matchAll(ATTRS)].map((m) => `${m[1]}="${m[2]}"`);
      // JSX text between tags; ignore generics such as `Array<string>` by requiring a closing tag shape
      const texts = [...src.matchAll(JSX_TEXT)]
        .map((m) => m[1]!)
        .filter((t) => !/^(string|number|boolean|null|undefined|React|TData|T)$/.test(t));
      expect({ attrs, texts }).toEqual({ attrs: [], texts: [] });
    });
  }
});

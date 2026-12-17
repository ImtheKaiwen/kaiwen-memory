import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const css = readFileSync(join(__dirname, '../src/styles/tokens.css'), 'utf8');
const index = readFileSync(join(__dirname, '../src/styles/index.css'), 'utf8');

function block(selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start).toBeGreaterThanOrEqual(0);
  let depth = 0;
  for (let i = css.indexOf('{', start); i < css.length; i++) {
    if (css[i] === '{') depth++;
    if (css[i] === '}' && --depth === 0) return css.slice(start, i + 1);
  }
  throw new Error('unterminated block');
}
const vars = (b: string) =>
  new Map([...b.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()]));
const light = vars(block(':root'));
const dark = vars(block('.dark'));

const REQUIRED_COLOURS = [
  'background',
  'foreground',
  'card',
  'card-foreground',
  'popover',
  'popover-foreground',
  'primary',
  'primary-foreground',
  'secondary',
  'secondary-foreground',
  'muted',
  'muted-foreground',
  'accent',
  'accent-foreground',
  'destructive',
  'border',
  'input',
  'ring',
  'surface-0',
  'surface-1',
  'surface-2',
  'surface-3',
  'success',
  'success-subtle',
  'warning',
  'warning-subtle',
  'info',
  'info-subtle',
  'danger',
  'danger-subtle',
];

// OKLCH -> linear sRGB -> relative luminance
function luminance(value: string): number {
  const m = /^oklch\(([\d.]+) ([\d.]+) ([\d.]+)(?: \/ [\d.]+%?)?\)$/.exec(value);
  if (!m) throw new Error(`not an opaque oklch colour: ${value}`);
  const [L, C, h] = [Number(m[1]), Number(m[2]), (Number(m[3]) * Math.PI) / 180];
  const a = C * Math.cos(h);
  const b = C * Math.sin(h);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const mm = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const r = 4.0767416621 * l - 3.3077115913 * mm + 0.2309699292 * s;
  const g = -1.2684380046 * l + 2.6097574011 * mm - 0.3413193965 * s;
  const bl = -0.0041960863 * l - 0.7034186147 * mm + 1.707614701 * s;
  const clamp = (x: number) => Math.min(1, Math.max(0, x));
  return 0.2126 * clamp(r) + 0.7152 * clamp(g) + 0.0722 * clamp(bl);
}
function contrast(fg: string, bg: string): number {
  const [a, b] = [luminance(fg), luminance(bg)].sort((x, y) => y - x);
  return (a! + 0.05) / (b! + 0.05);
}

describe('design tokens', () => {
  it.each([
    ['light', light],
    ['dark', dark],
  ] as const)('%s defines every colour token', (_name, map) => {
    expect(REQUIRED_COLOURS.filter((n) => !map.has(n))).toEqual([]);
  });

  it('defines typography, radius, shadow, motion and z-index tokens', () => {
    for (const n of [
      'font-family',
      'font-family-mono',
      'radius',
      'elevation-sm',
      'elevation-md',
      'elevation-lg',
      'duration-fast',
      'duration-normal',
      'duration-slow',
      'motion-ease',
      'z-dropdown',
      'z-overlay',
      'z-modal',
      'z-toast',
    ]) {
      expect(light.has(n), n).toBe(true);
    }
    expect(index).toContain('--text-sm');
    expect(index).toContain('--spacing');
  });

  it('uses no hard-coded hex colours, no brand fonts and no remote resources', () => {
    expect(css + index).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(css + index).not.toMatch(/url\(|https?:\/\/|@font-face/);
    expect(light.get('font-family')).toMatch(/system-ui/);
  });

  it('honours prefers-reduced-motion', () => {
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)/);
  });

  const PAIRS: [string, string][] = [
    ['foreground', 'background'],
    ['card-foreground', 'card'],
    ['popover-foreground', 'popover'],
    ['primary-foreground', 'primary'],
    ['secondary-foreground', 'secondary'],
    ['muted-foreground', 'background'],
    ['muted-foreground', 'muted'],
    ['accent-foreground', 'accent'],
    ['success', 'success-subtle'],
    ['warning', 'warning-subtle'],
    ['info', 'info-subtle'],
    ['danger', 'danger-subtle'],
    ['success', 'background'],
    ['danger', 'background'],
  ];
  for (const [mode, map] of [
    ['light', light],
    ['dark', dark],
  ] as const) {
    it.each(PAIRS)(`${mode}: %s on %s has WCAG AA text contrast (>= 4.5)`, (fg, bg) => {
      expect(contrast(map.get(fg)!, map.get(bg)!)).toBeGreaterThanOrEqual(4.5);
    });
  }

  it('destructive text on background meets 3:1 (large/graphical) in both modes', () => {
    expect(contrast(light.get('destructive')!, light.get('background')!)).toBeGreaterThanOrEqual(3);
    expect(contrast(dark.get('destructive')!, dark.get('background')!)).toBeGreaterThanOrEqual(3);
  });
});

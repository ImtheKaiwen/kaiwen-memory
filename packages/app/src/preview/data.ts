/** Deterministic synthetic data for the preview. Nothing here comes from, or resembles, a real vault. */
export type SyntheticKind = 'fact' | 'decision' | 'preference';

export interface SyntheticRow {
  id: string;
  title: string;
  kind: SyntheticKind;
  updated: number;
}

const KINDS: readonly SyntheticKind[] = ['fact', 'decision', 'preference'];
const BASE = Date.UTC(2026, 0, 1);

export const SYNTHETIC_ROW_COUNT = 10_000;

export function syntheticRow(index: number): SyntheticRow {
  return {
    id: `syn-${String(index + 1).padStart(5, '0')}`,
    title: `Synthetic memory ${index + 1}`,
    kind: KINDS[index % KINDS.length] ?? 'fact',
    updated: BASE + index * 3_600_000,
  };
}

/** One page of rows: stands in for a server-side paginated response. */
export function syntheticPage(pageIndex: number, pageSize: number): SyntheticRow[] {
  const start = pageIndex * pageSize;
  const end = Math.min(start + pageSize, SYNTHETIC_ROW_COUNT);
  return Array.from({ length: Math.max(end - start, 0) }, (_, i) => syntheticRow(start + i));
}

export const SECTION_IDS = [
  'catalogue',
  'buttons',
  'forms',
  'primitives',
  'validation',
  'overlays',
  'menus',
  'display',
  'inputs',
  'navigation',
  'panels',
  'ai',
  'charts',
  'code',
  'feedback',
  'states',
  'status',
  'table',
  'virtual',
  'blocked',
  'palette',
  'format',
  'keyboard',
  'layout',
  'cache',
] as const;
export type SectionId = (typeof SECTION_IDS)[number];

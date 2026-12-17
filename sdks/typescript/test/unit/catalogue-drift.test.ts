import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { CONTRACT_VERSION, ERROR_CODES, OPERATIONS } from '../../src/generated/catalogue.js';
import { CONTRACT_VERSION as PUBLIC_CONTRACT_VERSION, SUPPORTED_API } from '../../src/index.js';

const read = (p: string) => JSON.parse(readFileSync(new URL(`../../../../contracts/${p}`, import.meta.url), 'utf8'));

describe('generated decision table vs contracts/ (unit)', () => {
  const cat = read('api-catalogue.json');
  const oa = read('openapi.json');

  it('the catalogue pagination block agrees with the table: unbounded lists have no cursor and are never walked by an iterator', () => {
    const cursor = Object.keys(OPERATIONS).filter((k) => OPERATIONS[k as keyof typeof OPERATIONS].cursorPagination).sort();
    expect(cursor).toEqual([...cat.pagination.cursor_pages].sort());
    for (const id of cat.pagination.unbounded_lists) {
      expect(OPERATIONS[id as keyof typeof OPERATIONS].cursorPagination, id).toBe(false);
    }
    // no SDK iterator exists for an unbounded list (they return one response; the SDK does not pretend it is bounded)
    for (const id of cat.pagination.unbounded_lists) expect(cursor).not.toContain(id);
  });

  it('every catalogue operation is in the table with identical retry and idempotency facts, and nothing else', () => {
    expect(Object.keys(OPERATIONS).sort()).toEqual(cat.operations.map((o: any) => o.operation_id).sort());
    for (const o of cat.operations) {
      expect(OPERATIONS[o.operation_id as keyof typeof OPERATIONS], o.operation_id).toMatchObject({
        method: o.method,
        path: o.path,
        retry: o.retry,
        idempotencyKey: o.idempotency_key,
        expectedRevisionRequired: o.expected_revision_required,
        cursorPagination: o.cursor_pagination,
        auth: o.auth,
      });
    }
  });

  it('every catalogue error code is in the table with identical status, retry rule and outcome_unknown', () => {
    expect(Object.keys(ERROR_CODES).sort()).toEqual(cat.errors.map((e: any) => e.code).sort());
    for (const e of cat.errors) expect(ERROR_CODES[e.code as keyof typeof ERROR_CODES]).toMatchObject({ status: e.status, retry: e.retry, outcomeUnknown: e.outcome_unknown });
  });

  it('catalogue operations exist in openapi.json with the same method and path', () => {
    for (const o of cat.operations) expect(oa.paths[o.path]?.[o.method.toLowerCase()]?.operationId, o.operation_id).toBe(o.operation_id);
  });

  it('records the contract version and API generation it was generated from', () => {
    expect(CONTRACT_VERSION).toBe(oa.info.version);
    expect(PUBLIC_CONTRACT_VERSION).toBe(cat.versions.contract.value);
    expect(SUPPORTED_API).toBe(cat.versions.api.value);
  });

  it('operations that need an expected revision take it as a mandatory argument', () => {
    expect(Object.entries(OPERATIONS).filter(([, o]) => o.expectedRevisionRequired).map(([k]) => k).sort()).toEqual(['archive_memory', 'revalidate_memory', 'revert_memory', 'update_memory']);
  });

  it('pnpm run check:generated agrees (schema.ts and catalogue.ts are reproducible)', () => {
    const out = execFileSync(process.execPath, ['scripts/generate.mjs', '--check'], { cwd: new URL('../../', import.meta.url), encoding: 'utf8' });
    expect(out).toContain('up to date');
  });
});

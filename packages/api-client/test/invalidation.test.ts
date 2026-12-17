import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { QueryClient } from '@tanstack/react-query';
import {
  ApiCallError,
  InMemoryDraftStore,
  createInvalidationController,
  createQueryClient,
  QUERY_GC_TIME_MS,
  QUERY_STALE_TIME_MS,
  RETRYABLE_READ_ERRORS,
  detectVaultReplacement,
  discardReasonForError,
  queryKeys,
  shouldRetryRead,
  type DraftBinding,
} from '../src';

const ID = { vaultId: 'v1', lineageId: 'l1', instanceId: 'i1' };

function seed(qc: QueryClient) {
  qc.setQueryData(queryKeys.workspace('wsA').memory('m1'), { title: 'synthetic A' });
  qc.setQueryData(queryKeys.workspace('wsA').search({ q: 'x' }), { items: [] });
  qc.setQueryData(queryKeys.workspace('wsB').memory('m2'), { title: 'synthetic B' });
  qc.setQueryData(queryKeys.daemon.health(), { status: 'ok' });
}
const count = (qc: QueryClient) => qc.getQueryCache().getAll().length;

const binding = (over: Partial<DraftBinding> = {}): DraftBinding => ({
  vaultId: 'v1',
  lineageId: 'l1',
  workspaceId: 'wsA',
  principalId: 'p1',
  recordId: 'm1',
  baseRevision: 3,
  ...over,
});

describe('cache discard', () => {
  it.each(['authorization_changed', 'credential_changed', 'vault_replaced'] as const)(
    '%s discards every cached query',
    async (reason) => {
      const qc = createQueryClient();
      seed(qc);
      await createInvalidationController(qc).discard(reason, 'wsA');
      expect(count(qc)).toBe(0);
    },
  );

  it.each(['redaction', 'session_purge', 'workspace_changed'] as const)(
    '%s discards only the affected workspace',
    async (reason) => {
      const qc = createQueryClient();
      seed(qc);
      await createInvalidationController(qc).discard(reason, 'wsA');
      expect(qc.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toBeUndefined();
      expect(qc.getQueryData(queryKeys.workspace('wsA').search({ q: 'x' }))).toBeUndefined();
      expect(qc.getQueryData(queryKeys.workspace('wsB').memory('m2'))).toBeDefined();
      expect(qc.getQueryData(queryKeys.daemon.health())).toBeDefined();
    },
  );

  it('removes data instead of refetching it', async () => {
    const qc = createQueryClient();
    let fetches = 0;
    await qc.fetchQuery({
      queryKey: queryKeys.workspace('wsA').memory('m1'),
      queryFn: () => ++fetches,
    });
    await createInvalidationController(qc).discard('redaction', 'wsA');
    expect(count(qc)).toBe(0);
    expect(fetches).toBe(1);
  });

  it('cancels in-flight reads', async () => {
    const qc = createQueryClient();
    let aborted = false;
    const p = qc
      .fetchQuery({
        queryKey: queryKeys.workspace('wsA').memory('m1'),
        queryFn: ({ signal }) =>
          new Promise((_, reject) => {
            signal.addEventListener('abort', () => {
              aborted = true;
              reject(new Error('aborted'));
            });
          }),
        retry: false,
      })
      .catch(() => undefined);
    await createInvalidationController(qc).discard('credential_changed');
    await p;
    expect(aborted).toBe(true);
  });

  it('a changed vault, lineage or instance id replaces the vault', async () => {
    expect(detectVaultReplacement(ID, ID)).toBeUndefined();
    expect(detectVaultReplacement(undefined, ID)).toBeUndefined();
    for (const k of ['vaultId', 'lineageId', 'instanceId'] as const) {
      expect(detectVaultReplacement(ID, { ...ID, [k]: 'other' })).toBe('vault_replaced');
    }
    const qc = createQueryClient();
    const c = createInvalidationController(qc);
    expect(await c.observeIdentity(ID)).toBeUndefined();
    seed(qc);
    expect(await c.observeIdentity(ID)).toBeUndefined();
    expect(count(qc)).toBe(4);
    expect(await c.observeIdentity({ ...ID, lineageId: 'l2' })).toBe('vault_replaced');
    expect(count(qc)).toBe(0);
  });
});

describe('drafts (in memory only)', () => {
  it('returns a draft only while its whole binding holds', () => {
    const s = new InMemoryDraftStore();
    s.save(binding(), { title: 'synthetic draft' });
    expect(s.get(binding())).toBeDefined();
    expect(s.get(binding({ baseRevision: 4 }))).toBeUndefined();
    expect(s.get(binding({ principalId: 'p2' }))).toBeUndefined();
    expect(s.get(binding({ vaultId: 'v2' }))).toBeUndefined();
    expect(s.get(binding({ lineageId: 'l2' }))).toBeUndefined();
  });

  it('is deleted with a redaction, a session purge, a vault replacement and a credential change', async () => {
    for (const reason of [
      'redaction',
      'session_purge',
      'vault_replaced',
      'credential_changed',
    ] as const) {
      const qc = createQueryClient();
      const s = new InMemoryDraftStore();
      s.save(binding(), 'x');
      s.save(binding({ workspaceId: 'wsB', recordId: 'm9' }), 'y');
      await createInvalidationController(qc, s).discard(reason, 'wsA');
      expect(s.get(binding())).toBeUndefined();
      const keepsOther = reason === 'redaction' || reason === 'session_purge';
      expect(s.size).toBe(keepsOther ? 1 : 0);
    }
  });

  it('never touches web storage', () => {
    new InMemoryDraftStore().save(binding(), 'secret draft');
    expect(window.localStorage.length).toBe(0);
    expect(window.sessionStorage.length).toBe(0);
  });
});

describe('retry policy (derived from the generated error catalogue)', () => {
  const err = (status: number, code = 'X') => new ApiCallError({ code, message: 'm', status });
  const catalogue = JSON.parse(
    readFileSync(join(__dirname, '../../../contracts/api-catalogue.json'), 'utf8'),
  ) as { errors: { code: string; status: number; retry: string }[] };
  const byCode = (code: string) => catalogue.errors.find((e) => e.code === code)!;

  it('retries a read only for a code the contract marks `later` or `if_idempotent`, with its own status', () => {
    expect(shouldRetryRead(0, err(503, 'QUEUE_FULL'))).toBe(true);
    expect(shouldRetryRead(1, err(429, 'RATE_LIMITED'))).toBe(true);
    expect(shouldRetryRead(0, err(408, 'REQUEST_TIMEOUT'))).toBe(true);
    expect(shouldRetryRead(0, err(504, 'TIMEOUT'))).toBe(true); // if_idempotent: a read is idempotent
    expect(shouldRetryRead(0, err(500, 'INTERNAL'))).toBe(true);
  });

  it('the allowlist is exactly what the catalogue says (no hand-copied list)', () => {
    const expected = catalogue.errors
      .filter(
        (e) =>
          (e.retry === 'later' || e.retry === 'if_idempotent') &&
          discardReasonForError(e.code) === undefined,
      )
      .map((e) => `${e.code}:${e.status}`)
      .sort();
    expect([...RETRYABLE_READ_ERRORS].map(([c, st]) => `${c}:${st}`).sort()).toEqual(expected);
    expect(expected.length).toBeGreaterThan(0);
  });

  it('every catalogued code decides by its rule: retried iff later/if_idempotent, not privacy, not a quota', () => {
    for (const e of catalogue.errors) {
      const should =
        (e.retry === 'later' || e.retry === 'if_idempotent') &&
        discardReasonForError(e.code) === undefined &&
        e.code !== 'QUOTA_EXCEEDED' &&
        e.code !== 'EVENT_QUOTA_EXCEEDED';
      expect(shouldRetryRead(0, err(e.status, e.code)), `${e.code} (${e.retry})`).toBe(should);
    }
  });

  it('an unknown code is never retried, whatever the status', () => {
    for (const status of [408, 429, 500, 502, 503, 504])
      expect(shouldRetryRead(0, err(status, 'SOME_FUTURE_CODE')), String(status)).toBe(false);
    expect(shouldRetryRead(0, err(503, 'X'))).toBe(false);
  });

  it('a known code with the wrong status is never retried', () => {
    const queueFull = byCode('QUEUE_FULL');
    expect(shouldRetryRead(0, err(queueFull.status, 'QUEUE_FULL'))).toBe(true);
    expect(shouldRetryRead(0, err(queueFull.status === 503 ? 502 : 503, 'QUEUE_FULL'))).toBe(false);
    expect(shouldRetryRead(0, err(200, 'RATE_LIMITED'))).toBe(false);
  });

  it('quotas, privacy answers, client conditions and malformed errors are never retried', () => {
    expect(shouldRetryRead(0, err(429, 'QUOTA_EXCEEDED'))).toBe(false);
    expect(shouldRetryRead(0, err(429, 'EVENT_QUOTA_EXCEEDED'))).toBe(false);
    expect(shouldRetryRead(0, err(409, 'REDACTION_PENDING'))).toBe(false); // `later`, but a privacy answer
    expect(shouldRetryRead(0, err(503, 'REDACTION_PENDING'))).toBe(false);
    expect(shouldRetryRead(0, err(503, 'DAEMON_UNAVAILABLE'))).toBe(false);
    expect(shouldRetryRead(0, err(400, 'INVALID_ARGUMENT'))).toBe(false);
    expect(shouldRetryRead(0, err(409, 'CONFLICT'))).toBe(false);
    expect(shouldRetryRead(0, new Error('boom'))).toBe(false);
    expect(shouldRetryRead(0, undefined)).toBe(false);
    expect(shouldRetryRead(0, { code: 'QUEUE_FULL', status: 503 })).toBe(false); // not an ApiCallError
    expect(shouldRetryRead(0, new ApiCallError({ code: '', message: 'm', status: 503 }))).toBe(
      false,
    );
    expect(
      shouldRetryRead(
        0,
        new ApiCallError({ code: undefined as unknown as string, message: 'm', status: 503 }),
      ),
    ).toBe(false);
  });

  it('is bounded: at most two retries', () => {
    expect(shouldRetryRead(0, err(503, 'QUEUE_FULL'))).toBe(true);
    expect(shouldRetryRead(1, err(503, 'QUEUE_FULL'))).toBe(true);
    expect(shouldRetryRead(2, err(503, 'QUEUE_FULL'))).toBe(false);
    expect(shouldRetryRead(10, err(503, 'QUEUE_FULL'))).toBe(false);
  });

  it('never retries writes', () => {
    expect(createQueryClient().getDefaultOptions().mutations?.retry).toBe(false);
  });
});

describe('time settings are not privacy bounds', () => {
  it('staleTime is a refetch threshold: expired data stays in the cache and is not evicted', async () => {
    const qc = createQueryClient();
    qc.setQueryData(queryKeys.workspace('wsA').memory('m1'), { title: 'synthetic A' });
    await new Promise((r) => setTimeout(r, 20));
    const q = qc.getQueryCache().find({ queryKey: queryKeys.workspace('wsA').memory('m1') })!;
    expect(q.isStaleByTime(1)).toBe(true); // older than any staleTime, yet still there
    expect(qc.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toEqual({
      title: 'synthetic A',
    });
  });

  it('the defaults are positive freshness and garbage-collection windows, nothing more', () => {
    const o = createQueryClient().getDefaultOptions();
    expect(o.queries?.staleTime).toBe(QUERY_STALE_TIME_MS);
    expect(o.queries?.gcTime).toBe(QUERY_GC_TIME_MS);
    expect(o.queries?.refetchOnWindowFocus).toBe(false);
  });
});

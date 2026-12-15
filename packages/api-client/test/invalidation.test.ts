import { describe, expect, it } from 'vitest';
import type { QueryClient } from '@tanstack/react-query';
import {
  ApiCallError,
  InMemoryDraftStore,
  createInvalidationController,
  createQueryClient,
  detectVaultReplacement,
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

describe('retry policy', () => {
  const err = (status: number, code = 'X') => new ApiCallError({ code, message: 'm', status });
  it('retries transient read failures at most twice and never unknown or client errors', () => {
    expect(shouldRetryRead(0, err(503, 'QUEUE_FULL'))).toBe(true);
    expect(shouldRetryRead(1, err(429, 'RATE_LIMITED'))).toBe(true);
    expect(shouldRetryRead(2, err(503))).toBe(false);
    expect(shouldRetryRead(0, err(400, 'INVALID_ARGUMENT'))).toBe(false);
    expect(shouldRetryRead(0, err(409, 'CONFLICT'))).toBe(false);
    expect(shouldRetryRead(0, err(503, 'DAEMON_UNAVAILABLE'))).toBe(false);
    expect(shouldRetryRead(0, new Error('boom'))).toBe(false);
  });

  it('never retries writes and bounds the cache', () => {
    const o = createQueryClient().getDefaultOptions();
    expect(o.mutations?.retry).toBe(false);
    expect(o.queries?.gcTime).toBeLessThanOrEqual(10 * 60_000);
    expect(o.queries?.staleTime).toBeGreaterThan(0);
  });
});

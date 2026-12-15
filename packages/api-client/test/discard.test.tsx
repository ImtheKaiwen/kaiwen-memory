import { QueryClientProvider, useMutation } from '@tanstack/react-query';
import { act, render, screen, waitFor } from '@testing-library/react';
import { MockPlatformAdapter } from '@kaiwen-technologies/platform';
import * as React from 'react';
import { describe, expect, it, vi } from 'vitest';
import {
  ApiCallError,
  InMemoryDraftStore,
  attachErrorDiscard,
  createInvalidationController,
  createQueryClient,
  discardReasonForError,
  fingerprint,
  queryKeys,
  useOperationQuery,
} from '../src';

function Secret({ adapter, ws = 'wsA' }: { adapter: MockPlatformAdapter; ws?: string }) {
  const q = useOperationQuery<{ title: string }>({
    adapter,
    queryKey: queryKeys.workspace(ws).memory('m1'),
    call: { operationId: 'get_memory' },
  });
  return <p>{q.isPending ? 'pending' : q.isError ? `error:${q.error.code}` : q.data.title}</p>;
}

const secretAdapter = () => {
  let n = 0;
  return new MockPlatformAdapter({
    handlers: {
      get_memory: () => ({
        ok: true,
        status: 200,
        // after a discard the daemon would answer again; the second answer is a fresh, different value
        data: { title: n++ === 0 ? 'SYNTHETIC-SECRET' : 'fresh value' },
      }),
    },
  });
};

describe('discard and mounted observers', () => {
  it.each(['redaction', 'session_purge', 'workspace_changed'] as const)(
    'a mounted query stops showing discarded data after %s',
    async (reason) => {
      const client = createQueryClient();
      const adapter = secretAdapter();
      render(
        <QueryClientProvider client={client}>
          <Secret adapter={adapter} />
        </QueryClientProvider>,
      );
      expect(await screen.findByText('SYNTHETIC-SECRET')).toBeInTheDocument();
      await act(async () => {
        await createInvalidationController(client).discard(reason, 'wsA');
      });
      await waitFor(() => expect(screen.queryByText('SYNTHETIC-SECRET')).not.toBeInTheDocument());
      expect(await screen.findByText('fresh value')).toBeInTheDocument();
    },
  );

  it('a global reason discards observers of every workspace; a scoped one leaves other workspaces alone', async () => {
    const client = createQueryClient();
    const a = secretAdapter();
    const b = new MockPlatformAdapter({
      handlers: { get_memory: () => ({ ok: true, status: 200, data: { title: 'B-DATA' } }) },
    });
    render(
      <QueryClientProvider client={client}>
        <Secret adapter={a} ws="wsA" />
        <Secret adapter={b} ws="wsB" />
      </QueryClientProvider>,
    );
    await screen.findByText('SYNTHETIC-SECRET');
    await screen.findByText('B-DATA');
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    await screen.findByText('fresh value');
    expect(b.calls).toHaveLength(1); // wsB was not refetched
    await act(async () => {
      await createInvalidationController(client).discard('credential_changed');
    });
    await waitFor(() => expect(b.calls.length).toBeGreaterThan(1));
  });

  it('clears the mutation cache', async () => {
    const client = createQueryClient();
    function Writer() {
      const m = useMutation({ mutationFn: async () => 'written-secret' });
      return <button onClick={() => m.mutate()}>write</button>;
    }
    render(
      <QueryClientProvider client={client}>
        <Writer />
      </QueryClientProvider>,
    );
    act(() => screen.getByRole('button', { name: 'write' }).click());
    await waitFor(() => expect(client.getMutationCache().getAll()).toHaveLength(1));
    await act(async () => {
      await createInvalidationController(client).discard('credential_changed');
    });
    expect(client.getMutationCache().getAll()).toHaveLength(0);
  });

  it('workspace_changed without a workspace id clears all drafts', async () => {
    const client = createQueryClient();
    const drafts = new InMemoryDraftStore();
    const b = { vaultId: 'v', lineageId: 'l', principalId: 'p', recordId: 'r', baseRevision: 1 };
    drafts.save({ ...b, workspaceId: 'a' }, 1);
    drafts.save({ ...b, workspaceId: 'b' }, 2);
    await createInvalidationController(client, drafts).discard('workspace_changed');
    expect(drafts.size).toBe(0);
  });
});

describe('error codes trigger discards', () => {
  it('maps the catalogue codes to reasons', () => {
    expect(discardReasonForError('AUTHORIZATION_CHANGED')).toBe('authorization_changed');
    expect(discardReasonForError('PRINCIPAL_REVOKED')).toBe('authorization_changed');
    expect(discardReasonForError('CONSENT_NOT_CURRENT')).toBe('authorization_changed');
    expect(discardReasonForError('UNAUTHENTICATED')).toBe('credential_changed');
    expect(discardReasonForError('MEMORY_REDACTED')).toBe('redaction');
    expect(discardReasonForError('REDACTION_PENDING')).toBe('redaction');
    expect(discardReasonForError('SESSION_PURGED')).toBe('session_purge');
    expect(discardReasonForError('CONVERSATION_PURGED')).toBe('session_purge');
    expect(discardReasonForError('NOT_FOUND')).toBeUndefined();
    expect(discardReasonForError(undefined)).toBeUndefined();
    expect(discardReasonForError('toString')).toBeUndefined();
  });

  it('a failing query with MEMORY_REDACTED discards that workspace only', async () => {
    const client = createQueryClient();
    attachErrorDiscard(client, createInvalidationController(client));
    client.setQueryData(queryKeys.workspace('wsA').memory('other'), { v: 1 });
    client.setQueryData(queryKeys.workspace('wsB').memory('other'), { v: 2 });
    await client
      .fetchQuery({
        queryKey: queryKeys.workspace('wsA').memory('gone'),
        queryFn: () => {
          throw new ApiCallError({ code: 'MEMORY_REDACTED', message: 'x', status: 409 });
        },
        retry: false,
      })
      .catch(() => undefined);
    await waitFor(() =>
      expect(client.getQueryData(queryKeys.workspace('wsA').memory('other'))).toBeUndefined(),
    );
    expect(client.getQueryData(queryKeys.workspace('wsB').memory('other'))).toBeDefined();
  });

  it('UNAUTHENTICATED discards everything, also when it comes from a mutation', async () => {
    const client = createQueryClient();
    attachErrorDiscard(client, createInvalidationController(client));
    client.setQueryData(queryKeys.workspace('wsA').memory('m'), { v: 1 });
    client.setQueryData(queryKeys.daemon.health(), { ok: 1 });
    await client
      .getMutationCache()
      .build(client, {
        mutationFn: () =>
          Promise.reject(new ApiCallError({ code: 'UNAUTHENTICATED', message: 'x', status: 401 })),
      })
      .execute(undefined)
      .catch(() => undefined);
    await waitFor(() => expect(client.getQueryCache().getAll()).toHaveLength(0));
  });

  it('an unrelated error discards nothing', async () => {
    const client = createQueryClient();
    attachErrorDiscard(client, createInvalidationController(client));
    client.setQueryData(queryKeys.daemon.health(), { ok: 1 });
    await client
      .fetchQuery({
        queryKey: queryKeys.workspace('wsA').memory('x'),
        queryFn: () => {
          throw new ApiCallError({ code: 'NOT_FOUND', message: 'x', status: 404 });
        },
        retry: false,
      })
      .catch(() => undefined);
    await new Promise((r) => setTimeout(r, 20));
    expect(client.getQueryData(queryKeys.daemon.health())).toBeDefined();
  });

  it('a repeating error inside the cooldown does not loop; after it, it acts again', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    let t = 0;
    attachErrorDiscard(client, controller, { cooldownMs: 1000, now: () => t });
    const fail = (id: string) =>
      client
        .fetchQuery({
          queryKey: queryKeys.workspace('wsA').memory(id),
          queryFn: () => {
            throw new ApiCallError({ code: 'UNAUTHENTICATED', message: 'x', status: 401 });
          },
          retry: false,
        })
        .catch(() => undefined);
    await fail('1');
    await fail('2');
    await new Promise((r) => setTimeout(r, 10));
    expect(discard).toHaveBeenCalledTimes(1);
    t = 5000;
    await fail('3');
    await new Promise((r) => setTimeout(r, 10));
    expect(discard).toHaveBeenCalledTimes(2);
  });

  it('unsubscribes', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    const off = attachErrorDiscard(client, controller);
    off();
    await client
      .fetchQuery({
        queryKey: queryKeys.workspace('wsA').memory('x'),
        queryFn: () => {
          throw new ApiCallError({ code: 'UNAUTHENTICATED', message: 'x', status: 401 });
        },
        retry: false,
      })
      .catch(() => undefined);
    await new Promise((r) => setTimeout(r, 10));
    expect(discard).not.toHaveBeenCalled();
  });
});

describe('query keys do not contain raw request text', () => {
  it('fingerprints parameters: stable, order-independent, different for different input, no raw text', () => {
    const k = queryKeys.workspace('w').search({ q: 'my private search text', limit: 5 });
    expect(JSON.stringify(k)).not.toContain('private');
    expect(k).toEqual(queryKeys.workspace('w').search({ limit: 5, q: 'my private search text' }));
    expect(k).not.toEqual(queryKeys.workspace('w').search({ q: 'other text', limit: 5 }));
    for (const key of [
      queryKeys.workspace('w').memories({ cursor: 'secret-cursor' }),
      queryKeys.workspace('w').commits({ author: 'someone' }),
      queryKeys.workspace('w').receipts({ q: 'x-secret' }),
    ]) {
      expect(JSON.stringify(key)).not.toMatch(/secret|someone/);
    }
    expect(fingerprint(undefined)).toBe(fingerprint({}));
  });
});

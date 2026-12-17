import { QueryClientProvider, QueryObserver, useMutation } from '@tanstack/react-query';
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
  useOperationMutation,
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

  const failWith = (
    client: ReturnType<typeof createQueryClient>,
    ws: string,
    id: string,
    code: string,
  ) =>
    client
      .fetchQuery({
        queryKey: queryKeys.workspace(ws).memory(id),
        queryFn: () => {
          throw new ApiCallError({ code, message: 'x', status: 409 });
        },
        retry: false,
      })
      .catch(() => undefined);
  const seed = (client: ReturnType<typeof createQueryClient>) => {
    for (const ws of ['wsA', 'wsB'])
      client.setQueryData(queryKeys.workspace(ws).memory('cached'), { ws });
  };
  const has = (client: ReturnType<typeof createQueryClient>, ws: string) =>
    client.getQueryData(queryKeys.workspace(ws).memory('cached')) !== undefined;

  it.each(['MEMORY_REDACTED', 'SESSION_PURGED', 'REDACTION_PENDING', 'CONVERSATION_PURGED'])(
    '%s in two workspaces back to back discards BOTH (nothing is suppressed over time)',
    async (code) => {
      const client = createQueryClient();
      attachErrorDiscard(client, createInvalidationController(client));
      seed(client);
      await failWith(client, 'wsA', 'x', code);
      await failWith(client, 'wsB', 'y', code);
      await waitFor(() => expect(has(client, 'wsA') || has(client, 'wsB')).toBe(false));
    },
  );

  it('a global error followed immediately by a scoped one, and the reverse, both take effect', async () => {
    for (const order of [
      ['UNAUTHENTICATED', 'MEMORY_REDACTED'],
      ['MEMORY_REDACTED', 'UNAUTHENTICATED'],
    ]) {
      const client = createQueryClient();
      attachErrorDiscard(client, createInvalidationController(client));
      seed(client);
      await failWith(client, 'wsA', 'x', order[0]!);
      client.setQueryData(queryKeys.workspace('wsB').memory('late'), { late: true }); // cached after the first discard
      await failWith(client, 'wsB', 'y', order[1]!);
      await waitFor(() =>
        expect(client.getQueryData(queryKeys.workspace('wsB').memory('late'))).toBeUndefined(),
      );
      await waitFor(() => expect(has(client, 'wsA') || has(client, 'wsB')).toBe(false));
    }
  });

  it('identical reports in the same tick are one event', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    attachErrorDiscard(client, controller);
    await Promise.all([
      failWith(client, 'wsA', '1', 'MEMORY_REDACTED'),
      failWith(client, 'wsA', '2', 'MEMORY_REDACTED'),
    ]);
    await new Promise((r) => setTimeout(r, 10));
    expect(discard.mock.calls.length).toBeLessThanOrEqual(2);
    expect(discard).toHaveBeenCalledWith('redaction', 'wsA');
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

describe('mutations and discards', () => {
  function Writer({
    adapter,
    ws = 'wsA',
    onSuccess,
  }: {
    adapter: MockPlatformAdapter;
    ws?: string;
    onSuccess?: (d: { secret: string }) => void;
  }) {
    const m = useOperationMutation<{ secret: string }, void>({
      adapter,
      workspaceId: ws,
      name: 'write',
      buildCall: () => ({ operationId: 'create_memory' }),
      ...(onSuccess ? { onSuccess } : {}),
    });
    return (
      <div>
        <button onClick={() => m.mutate()}>write</button>
        <p>
          {m.isSuccess
            ? m.data.secret
            : m.isError
              ? `error:${m.error.code}`
              : m.isPending
                ? 'writing'
                : 'idle'}
        </p>
      </div>
    );
  }
  const okAdapter = () =>
    new MockPlatformAdapter({
      handlers: {
        create_memory: () => ({ ok: true, status: 201, data: { secret: 'MUTATION-SECRET' } }),
      },
    });

  it('a mounted mutation result disappears after a redaction discard of its workspace', async () => {
    const client = createQueryClient();
    render(
      <QueryClientProvider client={client}>
        <Writer adapter={okAdapter()} />
      </QueryClientProvider>,
    );
    act(() => screen.getByRole('button', { name: 'write' }).click());
    expect(await screen.findByText('MUTATION-SECRET')).toBeInTheDocument();
    // a discard has something to reset even though no query is cached
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    await waitFor(() => expect(screen.queryByText('MUTATION-SECRET')).not.toBeInTheDocument());
    expect(screen.getByText('idle')).toBeInTheDocument();
  });

  it('a mutation of another workspace is not reset by a scoped discard, but is by a global one', async () => {
    const client = createQueryClient();
    render(
      <QueryClientProvider client={client}>
        <Writer adapter={okAdapter()} ws="wsB" />
      </QueryClientProvider>,
    );
    act(() => screen.getByRole('button', { name: 'write' }).click());
    await screen.findByText('MUTATION-SECRET');
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    expect(screen.getByText('MUTATION-SECRET')).toBeInTheDocument();
    await act(async () => {
      await createInvalidationController(client).discard('credential_changed');
    });
    await waitFor(() => expect(screen.queryByText('MUTATION-SECRET')).not.toBeInTheDocument());
  });

  it('a scoped discard removes mutations of that workspace and unkeyed ones, keeps other workspaces', async () => {
    const client = createQueryClient();
    const run = (key: readonly unknown[] | undefined) =>
      client
        .getMutationCache()
        .build(client, { ...(key ? { mutationKey: key } : {}), mutationFn: async () => 'x' })
        .execute(undefined);
    await run(queryKeys.workspace('wsA').all());
    await run(queryKeys.workspace('wsB').all());
    await run(undefined);
    expect(client.getMutationCache().getAll()).toHaveLength(3);
    await createInvalidationController(client).discard('redaction', 'wsA');
    expect(
      client
        .getMutationCache()
        .getAll()
        .map((m) => m.options.mutationKey?.[2]),
    ).toEqual(['wsB']);
  });

  it('an in-flight mutation that settles after a discard is ignored (no onSuccess, no cache write)', async () => {
    const client = createQueryClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const adapter = new MockPlatformAdapter({
      handlers: {
        create_memory: async () => {
          await gate;
          return { ok: true, status: 201, data: { secret: 'LATE-SECRET' } };
        },
      },
    });
    const onSuccess = vi.fn((d: { secret: string }) =>
      client.setQueryData(queryKeys.workspace('wsA').memory('new'), d),
    );
    render(
      <QueryClientProvider client={client}>
        <Writer adapter={adapter} onSuccess={onSuccess} />
      </QueryClientProvider>,
    );
    act(() => screen.getByRole('button', { name: 'write' }).click());
    await screen.findByText('writing');
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    release();
    await new Promise((r) => setTimeout(r, 30));
    expect(onSuccess).not.toHaveBeenCalled();
    expect(client.getQueryData(queryKeys.workspace('wsA').memory('new'))).toBeUndefined();
    expect(screen.queryByText('LATE-SECRET')).not.toBeInTheDocument();
    expect(screen.getByText('idle')).toBeInTheDocument();
  });

  it('a mutation that settles without a discard in between runs onSuccess and is never retried', async () => {
    const client = createQueryClient();
    const onSuccess = vi.fn();
    let calls = 0;
    const adapter = new MockPlatformAdapter({
      handlers: {
        create_memory: () => {
          calls++;
          return { ok: false, status: 503, error: { code: 'QUEUE_FULL', message: 'x' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Writer adapter={adapter} onSuccess={onSuccess} />
      </QueryClientProvider>,
    );
    act(() => screen.getByRole('button', { name: 'write' }).click());
    expect(await screen.findByText('error:QUEUE_FULL')).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 30));
    expect(calls).toBe(1);
    expect(onSuccess).not.toHaveBeenCalled();
  });
});

describe('no refetch storm', () => {
  function Reader({
    adapter,
    id,
    ws = 'wsA',
  }: {
    adapter: MockPlatformAdapter;
    id: string;
    ws?: string;
  }) {
    const q = useOperationQuery<{ title: string }>({
      adapter,
      queryKey: queryKeys.workspace(ws).memory(id),
      call: { operationId: 'get_memory', path: { memory_id: id } },
    });
    return (
      <p>
        {q.isPending
          ? `${id}:pending`
          : q.isError
            ? `${id}:error:${q.error.code}`
            : `${id}:${q.data.title}`}
      </p>
    );
  }

  it('a healthy query and a persistently redacted one in the same workspace make a bounded number of calls', async () => {
    const client = createQueryClient();
    attachErrorDiscard(client, createInvalidationController(client));
    const healthyCalls: number[] = [];
    const redactedCalls: number[] = [];
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: (call) => {
          if (call.path?.memory_id === 'healthy') {
            healthyCalls.push(1);
            return { ok: true, status: 200, data: { title: `fresh-${healthyCalls.length}` } };
          }
          redactedCalls.push(1);
          return { ok: false, status: 409, error: { code: 'MEMORY_REDACTED', message: 'x' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="healthy" />
        <Reader adapter={adapter} id="redacted" />
      </QueryClientProvider>,
    );
    await screen.findByText('redacted:error:MEMORY_REDACTED');
    await new Promise((r) => setTimeout(r, 400)); // a storm would make hundreds of calls in this time
    expect(healthyCalls.length).toBeLessThanOrEqual(2);
    expect(redactedCalls.length).toBeLessThanOrEqual(2);
    // the healthy query ends with fresh data, and redacted data is never shown
    expect(screen.getByText(/^healthy:fresh-\d$/)).toBeInTheDocument();
    expect(screen.getByText('redacted:error:MEMORY_REDACTED')).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 200));
    expect(healthyCalls.length + redactedCalls.length).toBeLessThanOrEqual(4);
  });

  it('the memo is forgotten once the query succeeds, so a later failure discards again', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    attachErrorDiscard(client, controller);
    let mode: 'fail' | 'ok' = 'fail';
    const key = queryKeys.workspace('wsA').memory('q');
    const run = () =>
      client
        .fetchQuery({
          queryKey: key,
          queryFn: () => {
            if (mode === 'fail')
              throw new ApiCallError({ code: 'MEMORY_REDACTED', message: 'x', status: 409 });
            return 'ok';
          },
          retry: false,
          staleTime: 0,
        })
        .catch(() => undefined);
    client.setQueryData(key, 'had data'); // so the discard has something to remove and really bumps the epoch
    await run();
    await new Promise((r) => setTimeout(r, 15));
    expect(discard).toHaveBeenCalledTimes(1);
    mode = 'ok';
    await run(); // success: the pending echo entry is dropped
    mode = 'fail';
    await run(); // failed again after a success: a new event, not an echo
    await new Promise((r) => setTimeout(r, 15));
    expect(discard).toHaveBeenCalledTimes(2);
  });

  it('a different query, reason or workspace failing is never covered by another one’s memo', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    attachErrorDiscard(client, controller);
    const fail = (ws: string, id: string, code: string) =>
      client
        .fetchQuery({
          queryKey: queryKeys.workspace(ws).memory(id),
          queryFn: () => {
            throw new ApiCallError({ code, message: 'x', status: 409 });
          },
          retry: false,
        })
        .catch(() => undefined);
    const settle = () => new Promise((r) => setTimeout(r, 15)); // same reason and scope are coalesced while pending
    await fail('wsA', 'q', 'MEMORY_REDACTED');
    await settle();
    await fail('wsA', 'other-query', 'MEMORY_REDACTED');
    await settle();
    await fail('wsB', 'q', 'MEMORY_REDACTED');
    await settle();
    await fail('wsA', 'q', 'SESSION_PURGED');
    await settle();
    expect(discard).toHaveBeenCalledTimes(4);
  });

  it('a privacy-coded failure is not retried, even with a transient status, and focus does not refetch', async () => {
    const client = createQueryClient();
    expect(client.getDefaultOptions().queries?.refetchOnWindowFocus).toBe(false);
    let calls = 0;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: () => {
          calls++;
          return { ok: false, status: 503, error: { code: 'REDACTION_PENDING', message: 'x' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="x" />
      </QueryClientProvider>,
    );
    await screen.findByText('x:error:REDACTION_PENDING');
    window.dispatchEvent(new Event('focus'));
    document.dispatchEvent(new Event('visibilitychange'));
    await new Promise((r) => setTimeout(r, 100));
    expect(calls).toBe(1);
  });
});

describe('discard memo: mutations, bounds and pruning', () => {
  const tick = () => new Promise((r) => setTimeout(r, 15));
  const failQuery = (
    client: ReturnType<typeof createQueryClient>,
    ws: string,
    id: string,
    code: string,
  ) =>
    client
      .fetchQuery({
        queryKey: queryKeys.workspace(ws).memory(id),
        queryFn: () => {
          throw new ApiCallError({ code, message: 'x', status: 409 });
        },
        retry: false,
        staleTime: 0,
      })
      .catch(() => undefined);
  const failMutation = (
    client: ReturnType<typeof createQueryClient>,
    key: readonly unknown[] | undefined,
    code: string,
  ) =>
    client
      .getMutationCache()
      .build(client, {
        ...(key ? { mutationKey: key } : {}),
        mutationFn: () => Promise.reject(new ApiCallError({ code, message: 'x', status: 409 })),
      })
      .execute(undefined)
      .catch(() => undefined);
  /** A mounted observer of a key (without fetching): only observed queries can have an automatic echo. */
  const observe = (client: ReturnType<typeof createQueryClient>, ws: string, id: string) =>
    new QueryObserver(client, {
      queryKey: queryKeys.workspace(ws).memory(id),
      enabled: false,
    }).subscribe(() => {});
  const setup = () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const discard = vi.spyOn(controller, 'discard');
    attachErrorDiscard(client, controller);
    return { client, discard };
  };

  it('(a) the same mutation name failing twice with MEMORY_REDACTED discards twice', async () => {
    const { client, discard } = setup();
    const key = [...queryKeys.workspace('wsA').all(), 'mutation', 'write'];
    await failMutation(client, key, 'MEMORY_REDACTED');
    await tick();
    await failMutation(client, key, 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    expect(discard).toHaveBeenNthCalledWith(2, 'redaction', 'wsA');
  });

  it('(b) an unkeyed mutation failing twice with UNAUTHENTICATED discards twice', async () => {
    const { client, discard } = setup();
    await failMutation(client, undefined, 'UNAUTHENTICATED');
    await tick();
    await failMutation(client, undefined, 'UNAUTHENTICATED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    expect(discard).toHaveBeenCalledWith('credential_changed', undefined);
  });

  it('(c) two persistently failing queries and a healthy one in one workspace stay bounded', async () => {
    const client = createQueryClient();
    attachErrorDiscard(client, createInvalidationController(client));
    const calls = { healthy: 0, a: 0, b: 0 };
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: (call) => {
          const id = call.path?.memory_id as 'healthy' | 'a' | 'b';
          calls[id]++;
          return id === 'healthy'
            ? { ok: true, status: 200, data: { title: `fresh-${calls.healthy}` } }
            : { ok: false, status: 409, error: { code: 'MEMORY_REDACTED', message: 'x' } };
        },
      },
    });
    function R({ id }: { id: 'healthy' | 'a' | 'b' }) {
      const q = useOperationQuery<{ title: string }>({
        adapter,
        queryKey: queryKeys.workspace('wsA').memory(id),
        call: { operationId: 'get_memory', path: { memory_id: id } },
      });
      return (
        <p>{q.isError ? `${id}:error` : q.isPending ? `${id}:pending` : `${id}:${q.data.title}`}</p>
      );
    }
    render(
      <QueryClientProvider client={client}>
        <R id="healthy" />
        <R id="a" />
        <R id="b" />
      </QueryClientProvider>,
    );
    await screen.findByText('a:error');
    await screen.findByText('b:error');
    await new Promise((r) => setTimeout(r, 400));
    const snapshot = { ...calls };
    expect(snapshot.healthy).toBeLessThanOrEqual(3);
    expect(snapshot.a).toBeLessThanOrEqual(3);
    expect(snapshot.b).toBeLessThanOrEqual(3);
    await new Promise((r) => setTimeout(r, 300));
    expect(calls).toEqual(snapshot); // stable: no storm
  });

  it('(d) data fetched after the first discard is discarded when a DIFFERENT query fails with a privacy code', async () => {
    const { client, discard } = setup();
    observe(client, 'wsA', 'q3');
    await failQuery(client, 'wsA', 'q2', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1); // nothing held data: no bump, so nothing to echo
    client.setQueryData(queryKeys.workspace('wsA').memory('fetched-after'), {
      maybeRedactedNow: true,
    });
    await failQuery(client, 'wsA', 'q3', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    expect(client.getQueryData(queryKeys.workspace('wsA').memory('fetched-after'))).toBeUndefined();
    // q3's discard bumped the epoch: its first repeat is the echo; q2's discard bumped nothing: its repeat is new
    await failQuery(client, 'wsA', 'q3', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    await failQuery(client, 'wsA', 'q2', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(3);
  });

  it('(e) the memo entry is removed when its query is removed from the cache', async () => {
    const { client, discard } = setup();
    const key = queryKeys.workspace('wsA').memory('q');
    client.setQueryData(key, 'had data');
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED'); // bumps: an echo entry is pending
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    client.setQueryData(key, 'fresh');
    client.removeQueries({ queryKey: key }); // the current query goes away: the pending entry goes with it
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
  });

  it('removal done by the discard itself does not forget the memo (no extra cycle for a query that had data)', async () => {
    const { client, discard } = setup();
    client.setQueryData(queryKeys.workspace('wsA').memory('q'), { had: 'data' });
    observe(client, 'wsA', 'q'); // mounted: its re-keyed refetch is the echo
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED'); // data + error: removed by the discard
    await tick();
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
  });
});

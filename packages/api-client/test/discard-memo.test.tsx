import { QueryClientProvider, QueryObserver } from '@tanstack/react-query';
import { act, render, screen, waitFor } from '@testing-library/react';
import { MockPlatformAdapter } from '@kaiwen-technologies/platform';
import { describe, expect, it, vi } from 'vitest';
import {
  ApiCallError,
  InMemoryDraftStore,
  attachErrorDiscard,
  createInvalidationController,
  createQueryClient,
  epochStoreFor,
  queryKeys,
  useOperationMutation,
  useOperationQuery,
} from '../src';
import { MAX_DISCARD_MEMO_ENTRIES } from '../src/discard-errors';

const tick = (ms = 15) => new Promise((r) => setTimeout(r, ms));
type Client = ReturnType<typeof createQueryClient>;

function setup() {
  const client = createQueryClient();
  const controller = createInvalidationController(client);
  const real = controller.discard.bind(controller); // taken before the spy replaces it
  const discard = vi.spyOn(controller, 'discard');
  attachErrorDiscard(client, controller);
  return { client, controller, discard, real };
}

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

/** A mounted observer of a key (without fetching): only observed queries can have an automatic echo. */
function observe(client: Client, ws: string, id: string): () => void {
  return new QueryObserver(client, {
    queryKey: queryKeys.workspace(ws).memory(id),
    enabled: false,
  }).subscribe(() => {});
}

const failQuery = (client: Client, ws: string, id: string, code: string) =>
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

describe('repeated failures of a query that previously had data', () => {
  it('the failing refetch discards once; the re-keyed query failing the same way is the echo (exact counts)', async () => {
    const { client, discard } = setup();
    let calls = 0;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: () => {
          calls++;
          return calls === 1
            ? { ok: true, status: 200, data: { title: 'SYNTHETIC-SECRET' } }
            : { ok: false, status: 401, error: { code: 'UNAUTHENTICATED', message: 'x' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="m1" />
      </QueryClientProvider>,
    );
    expect(await screen.findByText('m1:SYNTHETIC-SECRET')).toBeInTheDocument(); // it HAD data
    await act(async () => {
      await client.refetchQueries({ queryKey: queryKeys.all() });
    });
    expect(await screen.findByText('m1:error:UNAUTHENTICATED')).toBeInTheDocument();
    await tick(200);
    // 1 initial read + 1 failing refetch + 1 re-keyed read: no loop
    expect(calls).toBe(3);
    expect(discard).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/SYNTHETIC-SECRET/)).not.toBeInTheDocument();
  });
});

describe('memo bookkeeping', () => {
  it('a removal that is NOT made by the running discard forgets the memo even while a discard runs', async () => {
    const { client, real, discard } = setup();
    const uKey = queryKeys.workspace('wsA').memory('U');
    client.setQueryData(uKey, 'had data'); // the first discard bumps, so an echo entry for U is pending
    await failQuery(client, 'wsA', 'U', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    client.setQueryData(uKey, 'U is back in the cache');
    // a second discard (another reason) that stays in flight until released
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    discard.mockImplementation(async (reason, ws) => {
      await gate;
      return real(reason, ws);
    });
    await failQuery(client, 'wsA', 'V', 'SESSION_PURGED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2); // V's discard is in flight
    client.removeQueries({ queryKey: queryKeys.workspace('wsA').memory('U') }); // unrelated removal
    release();
    await tick();
    await failQuery(client, 'wsA', 'U', 'MEMORY_REDACTED'); // memo of U must be gone: a new event
    await tick();
    expect(discard).toHaveBeenCalledTimes(3);
  });

  it('the garbage collection of an old-epoch query does not forget the live query�s pending echo', async () => {
    const { client, discard } = setup();
    let calls = 0;
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: async () => {
          calls++;
          if (calls === 1) return { ok: true, status: 200, data: { title: 'first' } };
          if (calls === 3) await gate; // the re-keyed refetch is still in flight while the old key is collected
          return { ok: false, status: 409, error: { code: 'MEMORY_REDACTED', message: 'x' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="m1" />
      </QueryClientProvider>,
    );
    await screen.findByText('m1:first');
    await act(async () => {
      await client.refetchQueries({ queryKey: queryKeys.all() });
    });
    await waitFor(() => expect(calls).toBe(3));
    expect(discard).toHaveBeenCalledTimes(1);
    // a superseded (epoch 0.0) entry of the same logical query is collected from the cache
    const oldKey = [...queryKeys.workspace('wsA').memory('m1'), { epoch: '0.0' }];
    client.setQueryData(oldKey, { title: 'stale' });
    client.removeQueries({ queryKey: oldKey, exact: true });
    release();
    await screen.findByText('m1:error:MEMORY_REDACTED');
    await tick(50);
    expect(discard).toHaveBeenCalledTimes(1); // still the echo of the discard that made this epoch
    expect(calls).toBe(3);
  });

  it('a failure of a query keyed with an epoch that is no longer current is ignored (started before the bump)', async () => {
    const { client, discard } = setup();
    const store = epochStoreFor(client);
    const staleKey = [...queryKeys.workspace('wsA').memory('m1'), { epoch: store.snapshot('wsA') }];
    store.bump('wsA'); // foreign bump: the epoch of the key above is now old
    await client
      .fetchQuery({
        queryKey: staleKey,
        queryFn: () => {
          throw new ApiCallError({ code: 'MEMORY_REDACTED', message: 'x', status: 409 });
        },
        retry: false,
      })
      .catch(() => undefined);
    await tick();
    expect(discard).not.toHaveBeenCalled();
  });

  it('a bump this attacher did not cause clears the memo', async () => {
    const { client, discard } = setup();
    client.setQueryData(queryKeys.workspace('wsA').memory('q'), 'had data'); // so the discard bumps
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    epochStoreFor(client).bump('wsA'); // e.g. an application-level discard
    await failQuery(client, 'wsA', 'q', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
  });

  it('is size-capped: the oldest entry is evicted, the newest is kept', async () => {
    const { client, discard } = setup();
    const total = MAX_DISCARD_MEMO_ENTRIES + 10;
    // one workspace per query: distinct events, so nothing is coalesced
    for (let i = 0; i < total; i++) {
      client.setQueryData(queryKeys.workspace(`ws${i}`).memory('q'), 'had data'); // each discard really bumps
      observe(client, `ws${i}`, 'q');
      await failQuery(client, `ws${i}`, 'q', 'MEMORY_REDACTED');
    }
    await tick(50);
    expect(discard).toHaveBeenCalledTimes(total);
    await failQuery(client, `ws${total - 1}`, 'q', 'MEMORY_REDACTED'); // newest: its pending echo is still there (and is consumed)
    await tick();
    expect(discard).toHaveBeenCalledTimes(total);
    await failQuery(client, 'ws0', 'q', 'MEMORY_REDACTED'); // oldest: evicted, so it is a new event again
    await tick();
    expect(discard).toHaveBeenCalledTimes(total + 1);
  });
});

describe('echo suppression is one-shot and only after a real bump', () => {
  it('a discard that bumps nothing creates no echo: a sibling that loads data later is discarded by the next failure', async () => {
    const { client, discard } = setup();
    const sibling = queryKeys.workspace('wsA').memory('S');
    await failQuery(client, 'wsA', 'Q', 'REDACTION_PENDING'); // the scope holds no data: the discard finds nothing
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    expect(epochStoreFor(client).snapshot('wsA')).toBe('0.0'); // no bump
    client.setQueryData(sibling, { secret: 'LOADED-AFTER' }); // a sibling loads data; then a new redaction
    await failQuery(client, 'wsA', 'Q', 'REDACTION_PENDING'); // Q refetches and fails the same way
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    expect(client.getQueryData(sibling)).toBeUndefined();
  });

  it('an unobserved covered query gets no echo entry: a fresh mount that fails is a new event', async () => {
    const { client, discard } = setup();
    const sibling = queryKeys.workspace('wsA').memory('S');
    client.setQueryData(sibling, 'sibling data'); // makes the first discard bump
    client.setQueryData(queryKeys.workspace('wsA').memory('Q'), 'had data'); // Q: cached, nobody mounted
    await failQuery(client, 'wsA', 'Q', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    expect(client.getQueryData(sibling)).toBeUndefined();
    client.setQueryData(sibling, { secret: 'LOADED-AFTER' }); // a sibling loads data at the new epoch
    await failQuery(client, 'wsA', 'Q', 'MEMORY_REDACTED'); // Q is mounted later and fails: not swallowed
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    expect(client.getQueryData(sibling)).toBeUndefined();
  });

  it('two overlapping discards of different workspaces: the one that bumps nothing records no echo', async () => {
    const { client, real, discard } = setup();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    discard.mockImplementation(async (reason, ws) => {
      if (ws === 'wsB') await gate; // wsB's discard (no data there) stays in flight
      return real(reason, ws);
    });
    observe(client, 'wsA', 'QA');
    observe(client, 'wsB', 'QB');
    client.setQueryData(queryKeys.workspace('wsA').memory('QA'), 'had data'); // wsA's discard bumps wsA
    await failQuery(client, 'wsB', 'QB', 'MEMORY_REDACTED'); // wsB: in flight, will bump nothing
    await failQuery(client, 'wsA', 'QA', 'MEMORY_REDACTED'); // wsA: bumps while wsB's discard is in flight
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
    release();
    await tick();
    expect(epochStoreFor(client).snapshot('wsB')).toBe('0.0'); // wsB never bumped
    // a sibling in wsB loads data, then QB fails again: wsB's earlier discard left no echo, so this is new
    const sibling = queryKeys.workspace('wsB').memory('S');
    client.setQueryData(sibling, { secret: 'LOADED-AFTER' });
    await failQuery(client, 'wsB', 'QB', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(3);
    expect(client.getQueryData(sibling)).toBeUndefined();
  });

  it('the first re-keyed failure is the echo and is consumed; the next failure at that epoch is new', async () => {
    const { client, discard } = setup();
    const key = queryKeys.workspace('wsA').memory('Q');
    client.setQueryData(key, 'had data');
    observe(client, 'wsA', 'Q');
    await failQuery(client, 'wsA', 'Q', 'MEMORY_REDACTED'); // bumps
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    await failQuery(client, 'wsA', 'Q', 'MEMORY_REDACTED'); // echo, consumed
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    await failQuery(client, 'wsA', 'Q', 'MEMORY_REDACTED'); // a later retry: new
    await tick();
    expect(discard).toHaveBeenCalledTimes(2);
  });

  it('a persistently failing mounted query, a sibling that fetched data at the new epoch and a manual refetch', async () => {
    const { client, discard } = setup();
    const calls = { S: 0, Q: 0 };
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: (call) => {
          const id = String(call.path?.memory_id) as 'S' | 'Q';
          calls[id]++;
          return id === 'S'
            ? { ok: true, status: 200, data: { title: `data-${calls.S}` } }
            : { ok: false, status: 409, error: { code: 'MEMORY_REDACTED', message: 'x' } };
        },
      },
    });
    const ui = (showQ: boolean) => (
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="S" />
        {showQ ? <Reader adapter={adapter} id="Q" /> : null}
      </QueryClientProvider>
    );
    const view = render(ui(false));
    await screen.findByText('S:data-1');
    view.rerender(ui(true)); // Q mounts, fails at epoch 0, the discard bumps, S refetches and Q's refetch is the echo
    await screen.findByText('Q:error:MEMORY_REDACTED');
    await screen.findByText('S:data-2');
    await tick(100);
    expect(discard).toHaveBeenCalledTimes(1);
    expect(calls).toEqual({ S: 2, Q: 2 });
    // S now holds data fetched at the new epoch. A manual refetch of Q fails again: a NEW event
    await act(async () => {
      await client.refetchQueries({
        queryKey: queryKeys.workspace('wsA').memory('Q'),
        type: 'active',
      });
    });
    await screen.findByText('S:data-3');
    await tick(150);
    expect(discard).toHaveBeenCalledTimes(2); // S's data was discarded and refetched
    expect(calls).toEqual({ S: 3, Q: 4 }); // Q: initial, echo, manual, echo of the second bump; then stable
  });
});

describe('coalescing and staggered failures', () => {
  it('identical reason and workspace reported while the discard has not bumped are one discard', async () => {
    const { client, real, discard } = setup();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    discard.mockImplementation(async (reason, ws) => {
      await gate;
      return real(reason, ws);
    });
    await failQuery(client, 'wsA', 'a', 'MEMORY_REDACTED');
    await tick();
    await failQuery(client, 'wsA', 'b', 'MEMORY_REDACTED');
    await failQuery(client, 'wsA', 'c', 'MEMORY_REDACTED');
    await tick();
    expect(discard).toHaveBeenCalledTimes(1);
    release();
    await tick();
  });

  it('N persistently failing mounted queries with staggered answers cost O(N) requests, one discard', async () => {
    const { client, discard } = setup();
    const N = 6;
    const calls: Record<string, number> = {};
    let failing = false;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: async (call) => {
          const id = String(call.path?.memory_id);
          calls[id] = (calls[id] ?? 0) + 1;
          if (!failing) return { ok: true, status: 200, data: { title: `ok-${id}` } };
          await tick(5 + Number(id.slice(1)) * 8); // answers arrive one after another
          return { ok: false, status: 401, error: { code: 'UNAUTHENTICATED', message: 'x' } };
        },
      },
    });
    const ids = Array.from({ length: N }, (_, i) => `q${i}`);
    render(
      <QueryClientProvider client={client}>
        {ids.map((id) => (
          <Reader key={id} adapter={adapter} id={id} />
        ))}
      </QueryClientProvider>,
    );
    for (const id of ids) await screen.findByText(`${id}:ok-${id}`);
    failing = true;
    await act(async () => {
      void client.refetchQueries({ queryKey: queryKeys.all() });
      await tick(30);
    });
    for (const id of ids)
      await screen.findByText(`${id}:error:UNAUTHENTICATED`, {}, { timeout: 3000 });
    await tick(300);
    const total = Object.values(calls).reduce((a, b) => a + b, 0);
    // N initial + N failing refetches + N re-keyed reads: linear, not quadratic
    expect(total).toBeLessThanOrEqual(3 * N);
    expect(discard).toHaveBeenCalledTimes(1);
    for (const id of ids) expect(screen.queryByText(`${id}:ok-${id}`)).not.toBeInTheDocument();
  });
});

describe('in-flight work, mounted observers and drafts', () => {
  it('an in-flight read that finishes after a discard never reaches the screen', async () => {
    const client = createQueryClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    let n = 0;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: async () => {
          const mine = n++;
          if (mine === 0) await gate;
          return { ok: true, status: 200, data: { title: mine === 0 ? 'LATE-SECRET' : 'fresh' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="m1" />
      </QueryClientProvider>,
    );
    await screen.findByText('m1:pending');
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    release();
    expect(await screen.findByText('m1:fresh')).toBeInTheDocument();
    expect(screen.queryByText(/LATE-SECRET/)).not.toBeInTheDocument();
    expect(
      client
        .getQueryCache()
        .getAll()
        .some((q) => JSON.stringify(q.state.data).includes('LATE')),
    ).toBe(false);
  });

  it('a mounted observer keeps showing data past staleTime and loses it only through a discard', async () => {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { ...client.getDefaultOptions().queries, staleTime: 1 } });
    let calls = 0;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: () => {
          calls++;
          return { ok: true, status: 200, data: { title: 'SECRET-VALUE' } };
        },
      },
    });
    render(
      <QueryClientProvider client={client}>
        <Reader adapter={adapter} id="m1" />
      </QueryClientProvider>,
    );
    await screen.findByText('m1:SECRET-VALUE');
    await tick(100); // far past staleTime
    expect(screen.getByText('m1:SECRET-VALUE')).toBeInTheDocument();
    expect(calls).toBe(1); // freshness did not evict, hide or refetch anything
    await act(async () => {
      await createInvalidationController(client).discard('redaction', 'wsA');
    });
    await waitFor(() => expect(screen.queryByText('m1:SECRET-VALUE')).not.toBeInTheDocument());
  });

  it('data written into the cache while the cancellation is pending does not survive the discard', async () => {
    const client = createQueryClient();
    client.setQueryData(queryKeys.workspace('wsA').memory('old'), { v: 1 });
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const realCancel = client.cancelQueries.bind(client);
    vi.spyOn(client, 'cancelQueries').mockImplementation(async (...a) => {
      await gate;
      return realCancel(...a);
    });
    const pending = createInvalidationController(client).discard('redaction', 'wsA');
    client.setQueryData(queryKeys.workspace('wsA').memory('late'), { v: 'written meanwhile' });
    release();
    await pending;
    expect(client.getQueryData(queryKeys.workspace('wsA').memory('late'))).toBeUndefined();
    expect(client.getQueryData(queryKeys.workspace('wsA').memory('old'))).toBeUndefined();
  });

  it('drafts are cleared and the data removed even when the cancellation fails; the caller sees the error', async () => {
    const client = createQueryClient();
    client.setQueryData(queryKeys.workspace('wsA').memory('m1'), { v: 1 });
    vi.spyOn(client, 'cancelQueries').mockRejectedValue(new Error('cancel failed'));
    const drafts = new InMemoryDraftStore();
    drafts.save(
      {
        vaultId: 'v',
        lineageId: 'l',
        workspaceId: 'wsA',
        principalId: 'p',
        recordId: 'r',
        baseRevision: 1,
      },
      'draft text',
    );
    await expect(
      createInvalidationController(client, drafts).discard('redaction', 'wsA'),
    ).rejects.toThrow('cancel failed');
    expect(drafts.size).toBe(0);
    expect(client.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toBeUndefined();
  });

  it('a rejected discard started by an error is not an unhandled rejection and does not stop later discards', async () => {
    const client = createQueryClient();
    const controller = createInvalidationController(client);
    const unhandled = vi.fn();
    process.on('unhandledRejection', unhandled);
    try {
      const discard = vi.spyOn(controller, 'discard').mockRejectedValueOnce(new Error('boom'));
      attachErrorDiscard(client, controller);
      await failQuery(client, 'wsA', 'a', 'MEMORY_REDACTED');
      await tick(30);
      expect(unhandled).not.toHaveBeenCalled();
      await failQuery(client, 'wsB', 'b', 'MEMORY_REDACTED');
      await tick(30);
      expect(discard).toHaveBeenCalledTimes(2);
    } finally {
      process.off('unhandledRejection', unhandled);
    }
  });

  it('drafts of the workspace are deleted by an error-triggered redaction discard', async () => {
    const client = createQueryClient();
    const drafts = new InMemoryDraftStore();
    const b = { vaultId: 'v', lineageId: 'l', principalId: 'p', recordId: 'r', baseRevision: 1 };
    drafts.save({ ...b, workspaceId: 'wsA' }, 'a');
    drafts.save({ ...b, workspaceId: 'wsB' }, 'b');
    attachErrorDiscard(client, createInvalidationController(client, drafts));
    await failQuery(client, 'wsA', 'x', 'MEMORY_REDACTED');
    await waitFor(() => expect(drafts.size).toBe(1));
  });
});

describe('useOperationMutation captures the epoch when mutate() is called', () => {
  it('a discard between mutate() and the start of the write makes its result stale', async () => {
    const client = createQueryClient();
    const onSuccess = vi.fn();
    const adapter = new MockPlatformAdapter({
      handlers: { create_memory: () => ({ ok: true, status: 201, data: { secret: 'S' } }) },
    });
    function Writer() {
      const m = useOperationMutation<{ secret: string }, string>({
        adapter,
        workspaceId: 'wsA',
        name: 'write',
        buildCall: () => ({ operationId: 'create_memory' }),
        onSuccess,
      });
      return (
        <button
          onClick={() => {
            m.mutate('v');
            // the discard lands before the mutation function has started
            epochStoreFor(client).bump('wsA');
          }}
        >
          write
        </button>
      );
    }
    render(
      <QueryClientProvider client={client}>
        <Writer />
      </QueryClientProvider>,
    );
    await act(async () => {
      screen.getByRole('button', { name: 'write' }).click();
      await tick(30);
    });
    expect(onSuccess).not.toHaveBeenCalled();
  });

  it('passes the caller’s variables to onSuccess and exposes them unwrapped', async () => {
    const client = createQueryClient();
    const onSuccess = vi.fn();
    const adapter = new MockPlatformAdapter({
      handlers: { create_memory: () => ({ ok: true, status: 201, data: { secret: 'S' } }) },
    });
    const seen: (string | undefined)[] = [];
    function Writer() {
      const m = useOperationMutation<{ secret: string }, string>({
        adapter,
        workspaceId: 'wsA',
        name: 'write',
        buildCall: (v) => ({ operationId: 'create_memory', body: { v } }),
        onSuccess,
      });
      seen.push(m.variables);
      return <button onClick={() => m.mutate('payload')}>write</button>;
    }
    render(
      <QueryClientProvider client={client}>
        <Writer />
      </QueryClientProvider>,
    );
    await act(async () => {
      screen.getByRole('button', { name: 'write' }).click();
      await tick(30);
    });
    expect(onSuccess).toHaveBeenCalledWith({ secret: 'S' }, 'payload');
    expect(seen).toContain('payload');
  });
});

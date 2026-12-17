import { QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import { MockPlatformAdapter } from '@kaiwen-technologies/platform';
import { describe, expect, it } from 'vitest';
import { createQueryClient, queryKeys, useOperationQuery } from '../src';

function Probe({ adapter }: { adapter: MockPlatformAdapter }) {
  const q = useOperationQuery<{ title: string }>({
    adapter,
    queryKey: queryKeys.workspace('wsA').memory('m1'),
    call: { operationId: 'get_memory', path: { memory_id: 'm1' } },
  });
  if (q.isPending) return <p>pending</p>;
  if (q.isError) return <p>{`error:${q.error.code}`}</p>;
  return <p>{q.data.title}</p>;
}

describe('useOperationQuery', () => {
  it('reads through the adapter', async () => {
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: () => ({ ok: true, status: 200, data: { title: 'Synthetic memory' } }),
      },
    });
    render(
      <QueryClientProvider client={createQueryClient()}>
        <Probe adapter={adapter} />
      </QueryClientProvider>,
    );
    expect(await screen.findByText('Synthetic memory')).toBeInTheDocument();
    expect(adapter.calls[0]?.operationId).toBe('get_memory');
  });

  it('surfaces API errors as typed errors (and an unavailable daemon is an error, not empty data)', async () => {
    const adapter = new MockPlatformAdapter({
      connection: { state: 'unavailable', reason: 'not_running' },
    });
    render(
      <QueryClientProvider client={createQueryClient()}>
        <Probe adapter={adapter} />
      </QueryClientProvider>,
    );
    expect(await screen.findByText('error:DAEMON_UNAVAILABLE')).toBeInTheDocument();
    expect(adapter.calls).toHaveLength(1);
  });

  it('aborts the request when the component unmounts', async () => {
    let signal: AbortSignal | undefined;
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: (call) => {
          signal = call.signal;
          return new Promise(() => {});
        },
      },
    });
    const view = render(
      <QueryClientProvider client={createQueryClient()}>
        <Probe adapter={adapter} />
      </QueryClientProvider>,
    );
    await waitFor(() => expect(signal).toBeDefined());
    expect(signal?.aborted).toBe(false);
    view.unmount();
    await waitFor(() => expect(signal?.aborted).toBe(true));
  });

  it('does not retry a client error', async () => {
    const adapter = new MockPlatformAdapter({
      handlers: {
        get_memory: () => ({ ok: false, status: 404, error: { code: 'NOT_FOUND', message: 'x' } }),
      },
    });
    render(
      <QueryClientProvider client={createQueryClient()}>
        <Probe adapter={adapter} />
      </QueryClientProvider>,
    );
    expect(await screen.findByText('error:NOT_FOUND')).toBeInTheDocument();
    expect(adapter.calls).toHaveLength(1);
  });
});

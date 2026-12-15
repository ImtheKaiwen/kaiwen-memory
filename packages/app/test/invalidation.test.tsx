import { queryKeys, type InMemoryDraftStore } from '@kaiwen-technologies/api-client';
import {
  MockPlatformAdapter,
  SYNTHETIC_CONNECTION,
  SYNTHETIC_IDENTITY,
} from '@kaiwen-technologies/platform';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { act, render, waitFor } from '@testing-library/react';
import * as React from 'react';
import { describe, expect, it } from 'vitest';
import { AppProviders } from '../src/AppProviders';
import { useInvalidation } from '../src/state/invalidation-provider';

const captured: { drafts?: InMemoryDraftStore; client?: QueryClient } = {};
function Capture() {
  const inv = useInvalidation();
  const qc = useQueryClient();
  React.useEffect(() => {
    captured.drafts = inv.drafts;
    captured.client = qc;
  });
  return null;
}

describe('InvalidationProvider', () => {
  it('discards cached queries and drafts when the daemon reports a different vault identity', async () => {
    const platform = new MockPlatformAdapter();
    render(
      <AppProviders platform={platform}>
        <Capture />
      </AppProviders>,
    );
    await waitFor(() => expect(captured.client).toBeDefined());
    const client = captured.client;
    const drafts = captured.drafts;
    client!.setQueryData(queryKeys.workspace('wsA').memory('m1'), { synthetic: true });
    drafts!.save(
      {
        vaultId: 'v',
        lineageId: 'l',
        workspaceId: 'wsA',
        principalId: 'p',
        recordId: 'm1',
        baseRevision: 1,
      },
      'draft',
    );
    // same identity again: nothing is discarded
    act(() => platform.setConnection(SYNTHETIC_CONNECTION));
    await new Promise((r) => setTimeout(r, 20));
    expect(client!.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toBeDefined();

    // a connection loss alone does not discard (the data is stale, not wrong) ...
    act(() => platform.setConnection({ state: 'unavailable', reason: 'not_running' }));
    await new Promise((r) => setTimeout(r, 20));
    expect(client!.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toBeDefined();

    // ... but a different lineage does
    act(() =>
      platform.setConnection({
        state: 'connected',
        apiVersion: 'v1',
        contractVersion: '1.1.0',
        identity: { ...SYNTHETIC_IDENTITY, lineageId: 'a-different-lineage' },
      }),
    );
    await waitFor(() =>
      expect(client!.getQueryData(queryKeys.workspace('wsA').memory('m1'))).toBeUndefined(),
    );
    expect(drafts!.size).toBe(0);
  });
});

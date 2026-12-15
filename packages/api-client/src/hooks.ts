import { useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import * as React from 'react';
import type { OperationCall, PlatformAdapter } from '@kaiwen-technologies/platform';
import { readOperation, type ApiCallError } from './client';
import { epochStoreFor } from './epoch';
import type { QueryKey } from './keys';

export interface UseOperationQueryOptions<T> {
  adapter: PlatformAdapter;
  queryKey: QueryKey;
  /** The read operation; the hook adds the abort signal. Only read operations belong here. */
  call: Omit<OperationCall, 'signal'>;
  enabled?: boolean;
  select?: (data: unknown) => T;
}

function workspaceOfKey(key: QueryKey): string | undefined {
  return key[0] === 'kaiwen' && key[1] === 'ws' && typeof key[2] === 'string' ? key[2] : undefined;
}

/**
 * A cancelable read through the platform adapter. React Query hands the query function an AbortSignal that is
 * aborted when the last observer unmounts (or the query is cancelled by a cache discard), and the signal is passed
 * on to the adapter call. The key carries the discard epoch, so after a discard a mounted component moves to a
 * fresh query instead of continuing to show discarded data. Writes must use mutations (never retried).
 */
export function useOperationQuery<T = unknown>(
  options: UseOperationQueryOptions<T>,
): UseQueryResult<T, ApiCallError> {
  const queryClient = useQueryClient();
  const store = epochStoreFor(queryClient);
  const workspaceId = workspaceOfKey(options.queryKey);
  const epoch = React.useSyncExternalStore(
    store.subscribe,
    () => store.snapshot(workspaceId),
    () => store.snapshot(workspaceId),
  );
  return useQuery<unknown, ApiCallError, T>({
    queryKey: [...options.queryKey, { epoch }],
    queryFn: ({ signal }) => readOperation<unknown>(options.adapter, { ...options.call, signal }),
    ...(options.enabled !== undefined ? { enabled: options.enabled } : {}),
    ...(options.select ? { select: options.select } : {}),
  });
}

import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import * as React from 'react';
import type { OperationCall, PlatformAdapter } from '@kaiwen-technologies/platform';
import { readOperation, type ApiCallError } from './client';
import { epochStoreFor } from './epoch';
import { queryKeys, type QueryKey } from './keys';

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

/** Thrown into a mutation that settles after a discard: its result must not be used. */
export class StaleMutationError extends Error {
  readonly code = 'DISCARDED';
  constructor() {
    super('The result was discarded because the cached data it belongs to was discarded.');
    this.name = 'StaleMutationError';
  }
}

export interface UseOperationMutationOptions<TData, TVars> {
  adapter: PlatformAdapter;
  /** Workspace the write belongs to; keys the mutation so a workspace-scoped discard can find it. */
  workspaceId: string;
  /** Short name of the write (part of the mutation key). */
  name: string;
  buildCall: (variables: TVars) => Omit<OperationCall, 'signal'>;
  /**
   * Runs only for a write that was started AND settled in the same discard epoch. Write to the cache only from
   * here (or from `onSettled` after checking the same rule); never from the component after `mutateAsync`.
   */
  onSuccess?: (data: TData, variables: TVars) => void;
}

/**
 * A write through the platform adapter. Never retried. If a discard (redaction, purge, authorization or credential
 * change, workspace change, vault replacement) happens while it runs, its result is ignored: `onSuccess` does not
 * run and nothing is written into the new cache. A mounted component's mutation state is reset by every discard
 * that covers its workspace, so a discarded result never stays on screen. The write itself cannot be undone, so
 * its outcome is unknown to the caller; the daemon remains the authority.
 */
export function useOperationMutation<TData = unknown, TVars = void>(
  options: UseOperationMutationOptions<TData, TVars>,
) {
  const queryClient = useQueryClient();
  const store = epochStoreFor(queryClient);
  const epoch = React.useSyncExternalStore(
    store.subscribe,
    () => store.snapshot(options.workspaceId),
    () => store.snapshot(options.workspaceId),
  );
  // The epoch is captured when the caller invokes mutate()/mutateAsync(), not when the mutation function runs:
  // a discard between the call and the execution (queued, scheduled, retried by the cache) already makes it stale.
  type Wrapped = { readonly variables: TVars; readonly startedIn: string };
  const mutation = useMutation<TData, ApiCallError | StaleMutationError, Wrapped>({
    mutationKey: [...queryKeys.workspace(options.workspaceId).all(), 'mutation', options.name],
    retry: false,
    mutationFn: async ({ variables, startedIn }) => {
      const data = await readOperation<TData>(options.adapter, options.buildCall(variables));
      if (store.snapshot(options.workspaceId) !== startedIn) throw new StaleMutationError();
      return data;
    },
    ...(options.onSuccess
      ? { onSuccess: (data: TData, w: Wrapped) => options.onSuccess?.(data, w.variables) }
      : {}),
  });
  const { reset } = mutation;
  const seen = React.useRef(epoch);
  React.useEffect(() => {
    if (seen.current !== epoch) {
      seen.current = epoch;
      reset();
    }
  }, [epoch, reset]);
  const wrap = (variables: TVars): Wrapped => ({
    variables,
    startedIn: store.snapshot(options.workspaceId),
  });
  const { mutate, mutateAsync } = mutation;
  return {
    ...mutation,
    variables: mutation.variables?.variables,
    mutate: (variables: TVars, callbacks?: Parameters<typeof mutate>[1]) =>
      mutate(wrap(variables), callbacks),
    mutateAsync: (variables: TVars, callbacks?: Parameters<typeof mutateAsync>[1]) =>
      mutateAsync(wrap(variables), callbacks),
  };
}

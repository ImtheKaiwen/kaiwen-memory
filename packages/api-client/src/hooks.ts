import { useQuery, type UseQueryResult } from '@tanstack/react-query';
import type { OperationCall, PlatformAdapter } from '@kaiwen-technologies/platform';
import { readOperation, type ApiCallError } from './client';
import type { QueryKey } from './keys';

export interface UseOperationQueryOptions<T> {
  adapter: PlatformAdapter;
  queryKey: QueryKey;
  /** The read operation; the hook adds the abort signal. Only read operations belong here. */
  call: Omit<OperationCall, 'signal'>;
  enabled?: boolean;
  select?: (data: unknown) => T;
}

/**
 * A cancelable read through the platform adapter. React Query hands the query function an AbortSignal that is
 * aborted when the last observer unmounts (or the query is cancelled by a cache discard), and the signal is passed
 * on to the adapter call. Writes must use mutations (never retried) and are not covered by this hook.
 */
export function useOperationQuery<T = unknown>(
  options: UseOperationQueryOptions<T>,
): UseQueryResult<T, ApiCallError> {
  return useQuery<unknown, ApiCallError, T>({
    queryKey: options.queryKey,
    queryFn: ({ signal }) => readOperation<unknown>(options.adapter, { ...options.call, signal }),
    ...(options.enabled !== undefined ? { enabled: options.enabled } : {}),
    ...(options.select ? { select: options.select } : {}),
  });
}

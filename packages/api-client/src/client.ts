import { QueryClient } from '@tanstack/react-query';
import { discardReasonForError } from './discard-errors';
import type {
  OperationCall,
  OperationResult,
  PlatformAdapter,
} from '@kaiwen-technologies/platform';

/** An API error as a thrown value (query functions must throw to enter the error state). */
export class ApiCallError extends Error {
  readonly code: string;
  readonly status: number;
  readonly field?: string;
  constructor(init: { code: string; message: string; status: number; field?: string }) {
    super(init.message);
    this.name = 'ApiCallError';
    this.code = init.code;
    this.status = init.status;
    if (init.field !== undefined) this.field = init.field;
  }
}

/** Reads only: calls the daemon through the adapter and throws ApiCallError for `ok: false`. */
export async function readOperation<T>(adapter: PlatformAdapter, call: OperationCall): Promise<T> {
  const result: OperationResult<T> = await adapter.call<T>(call);
  if (result.ok) return result.data;
  const e = result.error;
  throw new ApiCallError({
    code: e.code,
    message: e.message,
    status: result.status,
    ...(e.field !== undefined ? { field: e.field } : {}),
  });
}

/** Bounded retry for reads: transient transport/5xx/429-style failures only, at most twice. */
export function shouldRetryRead(failureCount: number, error: unknown): boolean {
  if (failureCount >= 2) return false;
  if (!(error instanceof ApiCallError)) return false;
  // a privacy/authorization answer is final: retrying only re-requests what must not be shown
  if (discardReasonForError(error.code) !== undefined) return false;
  // Never retry an unknown code or a client error; 408/429/502/503/504 are transient.
  return [408, 429, 502, 503, 504].includes(error.status) && error.code !== 'DAEMON_UNAVAILABLE';
}

export const QUERY_STALE_TIME_MS = 30_000;
export const QUERY_GC_TIME_MS = 5 * 60_000;

/** One QueryClient configuration for every runtime. Writes are never retried automatically. */
export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: QUERY_STALE_TIME_MS,
        gcTime: QUERY_GC_TIME_MS,
        retry: shouldRetryRead,
        refetchOnWindowFocus: false,
        refetchOnReconnect: false,
      },
      mutations: { retry: false, gcTime: QUERY_GC_TIME_MS },
    },
  });
}

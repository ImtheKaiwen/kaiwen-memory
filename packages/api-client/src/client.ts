import { QueryClient } from '@tanstack/react-query';
// the generated error catalogue (contracts/api-catalogue.json): the single source of the retry rules below
import { errors as catalogueErrors } from '../../../contracts/api-catalogue.json';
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

/** Attempts after the first one that a failed read may get. */
export const MAX_READ_RETRIES = 2;

/** Catalogue retry rules that allow repeating a READ (reads are idempotent): `later`, and `if_idempotent`. */
const READ_RETRY_RULES: ReadonlySet<string> = new Set(['later', 'if_idempotent']);
/** Never retried, whatever the catalogue says: a quota only changes after something else does. */
const NEVER_RETRIED: ReadonlySet<string> = new Set(['QUOTA_EXCEEDED', 'EVENT_QUOTA_EXCEEDED']);

/**
 * Error code -> HTTP status of the catalogued errors a read may be retried for. Derived from
 * `contracts/api-catalogue.json` at build time (never copied by hand): a code is retryable for a read only if the
 * contract says `later` or `if_idempotent`, it is not a quota and not a privacy/authorization answer.
 */
export const RETRYABLE_READ_ERRORS: ReadonlyMap<string, number> = new Map(
  (catalogueErrors as readonly { code: string; status: number; retry: string }[])
    .filter(
      (e) =>
        READ_RETRY_RULES.has(e.retry) &&
        !NEVER_RETRIED.has(e.code) &&
        discardReasonForError(e.code) === undefined,
    )
    .map((e) => [e.code, e.status] as const),
);

/**
 * Bounded retry for READS. A read is retried (at most `MAX_READ_RETRIES` times) only when the error is an
 * `ApiCallError` whose code is catalogued with a retry rule of `later` or `if_idempotent` AND whose HTTP status
 * is the one the catalogue gives for that code. The status alone never decides: an unknown code, a known code with
 * another status, a malformed error, a quota, a privacy or authorization answer and a client-side condition such
 * as an unavailable daemon are never retried.
 */
export function shouldRetryRead(failureCount: number, error: unknown): boolean {
  if (failureCount >= MAX_READ_RETRIES) return false;
  if (!(error instanceof ApiCallError)) return false;
  // a privacy/authorization answer is final: retrying only re-requests what must not be shown
  if (discardReasonForError(error.code) !== undefined) return false;
  if (typeof error.code !== 'string' || NEVER_RETRIED.has(error.code)) return false;
  const catalogued = RETRYABLE_READ_ERRORS.get(error.code);
  return catalogued !== undefined && catalogued === error.status;
}

/**
 * How long fetched data counts as fresh (React Query `staleTime`): a REFETCH-SCHEDULING threshold only. It is NOT
 * a privacy bound: stale data is not evicted and a mounted observer keeps showing it until a discard removes it
 * (see invalidation.ts). Redacted or no longer authorized content disappears only through a discard, never
 * because this time passed.
 */
export const QUERY_STALE_TIME_MS = 30_000;
/** Unobserved queries are garbage collected after this time. Mounted observers are never affected: not a privacy bound either. */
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

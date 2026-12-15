import { ERROR_CODES, OPERATIONS, type OperationId, type RetryRule } from './generated/catalogue.js';

export interface RetryOptions {
  /** Total attempts including the first (default 3). 1 disables retries. */
  maxAttempts?: number;
  /** First backoff step in ms (default 100); exponential, full jitter. */
  baseDelayMs?: number;
  /** Upper bound of one backoff step (default 2000). */
  maxDelayMs?: number;
  /** A `Retry-After` longer than this ends the retries and the error is thrown (default 10000). */
  maxRetryAfterMs?: number;
  /** Test seams. */
  sleep?: (ms: number, signal?: AbortSignal) => Promise<void>;
  random?: () => number;
}

export interface ResolvedRetry {
  maxAttempts: number;
  baseDelayMs: number;
  maxDelayMs: number;
  maxRetryAfterMs: number;
  sleep: (ms: number, signal?: AbortSignal) => Promise<void>;
  random: () => number;
}

export function abortableSleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(signal.reason);
    const t = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      clearTimeout(t);
      reject(signal!.reason);
    };
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

export function resolveRetry(opt: RetryOptions | false | undefined): ResolvedRetry {
  const o = opt === false ? { maxAttempts: 1 } : (opt ?? {});
  const maxAttempts = o.maxAttempts ?? 3;
  if (!Number.isInteger(maxAttempts) || maxAttempts < 1 || maxAttempts > 10) {
    throw new RangeError('retry.maxAttempts must be an integer from 1 to 10');
  }
  const r = o as RetryOptions;
  return {
    maxAttempts,
    baseDelayMs: r.baseDelayMs ?? 100,
    maxDelayMs: r.maxDelayMs ?? 2000,
    maxRetryAfterMs: r.maxRetryAfterMs ?? 10_000,
    sleep: r.sleep ?? abortableSleep,
    random: r.random ?? Math.random,
  };
}

/** The catalogue rules under which an operation may be repeated automatically. */
export const AUTO_RETRY_RULES: ReadonlySet<RetryRule> = new Set<RetryRule>(['safe', 'same_idempotency_key', 'natural_key']);

export function operationRetryRule(id: OperationId | undefined): RetryRule {
  return id === undefined ? 'never' : OPERATIONS[id].retry;
}

/** A write is anything that is not a catalogued-safe read (POST search is a read; compile_context is a write). */
export function isMutating(rule: RetryRule): boolean {
  return rule !== 'safe';
}

/**
 * May this operation be repeated automatically at all?
 * `same_idempotency_key` needs a key actually present on the request.
 */
export function mayRetryOperation(rule: RetryRule, hasIdempotencyKey: boolean): boolean {
  if (!AUTO_RETRY_RULES.has(rule)) return false;
  if (rule === 'same_idempotency_key') return hasIdempotencyKey;
  return true;
}

export type ResponseRetryClass = 'backoff' | 'idempotent_only' | 'never';

/**
 * How a daemon error answer may be retried, from the catalogue (never from the status alone):
 * 429/503 with a `later` code back off; 500/504 with an `if_idempotent` code are retried
 * (the caller has already established the operation is retryable). Unknown codes are never retried.
 */
export function classifyErrorResponse(status: number, code: string): ResponseRetryClass {
  if (!Object.prototype.hasOwnProperty.call(ERROR_CODES, code)) return 'never';
  const info = ERROR_CODES[code as keyof typeof ERROR_CODES];
  if (info.status !== status) return 'never';
  if ((status === 429 || status === 503) && info.retry === 'later') return 'backoff';
  if ((status === 500 || status === 504) && info.retry === 'if_idempotent') return 'idempotent_only';
  return 'never';
}

/** `Retry-After`: delta-seconds or an HTTP date. Returns ms or undefined. */
export function parseRetryAfter(value: string | undefined, now: number = Date.now()): number | undefined {
  if (value === undefined) return undefined;
  const v = value.trim();
  if (/^\d+$/.test(v)) return Math.min(Number(v) * 1000, Number.MAX_SAFE_INTEGER);
  const t = Date.parse(v);
  if (Number.isNaN(t)) return undefined;
  return Math.max(0, t - now);
}

export function backoffDelay(attempt: number, r: ResolvedRetry): number {
  const ceiling = Math.min(r.maxDelayMs, r.baseDelayMs * 2 ** (attempt - 1));
  return Math.floor(r.random() * ceiling);
}

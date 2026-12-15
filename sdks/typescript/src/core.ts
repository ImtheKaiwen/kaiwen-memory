import { randomUUID } from 'node:crypto';
import { assertSupportedEnvironment } from './environment.js';
import {
  ConfigurationError,
  IncompatibleDaemonError,
  KaiwenError,
  KaiwenSdkError,
  KaiwenTransportError,
  ConnectionLostError,
  CredentialContinuityError,
  DaemonUnavailableError,
  ProtocolError,
  RequestAbortedError,
  RequestTimeoutError,
  TransportFailure,
  UnknownOutcomeError,
  makeKaiwenError,
  type UnknownOutcomeReason,
} from './errors.js';
import { ERROR_CODES, OPERATIONS, type OperationId } from './generated/catalogue.js';
import { parseBaseUrl } from './loopback.js';
import {
  backoffDelay,
  classifyErrorResponse,
  isMutating,
  mayRetryOperation,
  operationRetryRule,
  parseRetryAfter,
  resolveRetry,
  type ResolvedRetry,
  type RetryOptions,
} from './retry.js';
import { CredentialScope, Secret, assertTokenShape } from './secret.js';
import { NodeFetchTransport, type Transport } from './transport.js';

/** The API generation this SDK speaks (`health.api_version`). */
export const SUPPORTED_API = 'v1';
export const SDK_NAME = '@kaiwen-technologies/memory';
export const SDK_VERSION = '0.1.0-dev.0';

export interface CoreOptions {
  baseUrl: string;
  token?: string;
  tokenProvider?: () => string | Promise<string>;
  /** Deadline of one attempt in ms (default 30000). */
  timeoutMs?: number;
  retry?: RetryOptions | false;
  allowNonLoopback?: boolean;
  transport?: Transport;
  /** `lazy` (default): one `health` check before the first other call. `manual`: only `health()` checks. */
  compatibility?: 'lazy' | 'manual';
  maxResponseBytes?: number;
}

/** Options every operation accepts. */
export interface CallOptions {
  signal?: AbortSignal;
  /** Overrides the client's per-attempt timeout. */
  timeoutMs?: number;
  /**
   * For operations that honour `Idempotency-Key`: your own key (1-128 of A-Za-z0-9._:-).
   * Default: one random key per logical call, reused by every automatic retry.
   */
  idempotencyKey?: string;
  /**
   * Internal: the pagination iterators set this so every page of one walk is read under one principal.
   * Do not set it yourself.
   */
  credentialScope?: CredentialScope;
}

export interface CallParams {
  path?: Record<string, string>;
  query?: Record<string, string | number | boolean | null | undefined>;
  body?: unknown;
  headers?: Record<string, string>;
}

export interface PreparedCall {
  operationId: OperationId | undefined;
  method: string;
  pathAndQuery: string;
  headers: Record<string, string>;
  body?: string;
  anonymousOk: boolean;
  anonymous: boolean;
}

const KEY_RE = /^[A-Za-z0-9._:-]{1,128}$/;
const TEMPLATES = (Object.keys(OPERATIONS) as OperationId[]).map((id) => {
  const op = OPERATIONS[id];
  const re = new RegExp('^' + op.path.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace(/\{[a-z_]+\}/g, '[^/]+') + '$');
  return { id, method: op.method as string, re };
});

/** Finds the catalogued operation of a concrete method and path (without query), if any. */
export function matchOperation(method: string, pathname: string): OperationId | undefined {
  return TEMPLATES.find((t) => t.method === method && t.re.test(pathname))?.id;
}

function buildQuery(q: CallParams['query']): string {
  if (!q) return '';
  const sp = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== null) sp.set(k, String(v));
  const s = sp.toString();
  return s === '' ? '' : `?${s}`;
}

function fillPath(template: string, params: Record<string, string> | undefined): string {
  return template.replace(/\{([a-z_]+)\}/g, (_m, name: string) => {
    const v = params?.[name];
    if (typeof v !== 'string' || v === '') throw new ConfigurationError(`path parameter ${name} is required`);
    if (v === '.' || v === '..') throw new ConfigurationError(`path parameter ${name} must not be "." or ".."`);
    return encodeURIComponent(v);
  });
}

interface ParsedError {
  code: string;
  message: string;
  field?: string | null;
  items?: string[] | null;
  expectedRevision?: number | null;
  currentRevision?: number | null;
}

function parseErrorBody(text: string): ParsedError | undefined {
  let j: any;
  try {
    j = JSON.parse(text);
  } catch {
    return undefined;
  }
  const e = j?.error;
  if (!e || typeof e.code !== 'string' || typeof e.message !== 'string') return undefined;
  return {
    code: e.code,
    message: e.message,
    field: typeof e.field === 'string' ? e.field : null,
    items: Array.isArray(e.items) ? e.items.filter((x: unknown) => typeof x === 'string') : null,
    expectedRevision: typeof e.expected_revision === 'number' ? e.expected_revision : null,
    currentRevision: typeof e.current_revision === 'number' ? e.current_revision : null,
  };
}

/** Internal: a wait on the token provider ended by the deadline or the caller's signal. */
class TokenWaitEnded extends Error {
  readonly kind: 'timeout' | 'aborted';
  constructor(kind: 'timeout' | 'aborted', readonly reason?: unknown) {
    super(kind);
    this.kind = kind;
  }
}

function waitFor<T>(p: Promise<T>, ms: number, signal?: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    if (signal?.aborted) return reject(new TokenWaitEnded('aborted', signal.reason));
    const done = () => {
      clearTimeout(t);
      signal?.removeEventListener('abort', onAbort);
    };
    const t = setTimeout(() => {
      done();
      reject(new TokenWaitEnded('timeout'));
    }, ms);
    const onAbort = () => {
      done();
      reject(new TokenWaitEnded('aborted', signal!.reason));
    };
    signal?.addEventListener('abort', onAbort, { once: true });
    p.then(
      (v) => {
        done();
        resolve(v);
      },
      (e) => {
        done();
        reject(e);
      },
    );
  });
}

/** Removes the credential and any `Bearer ...` from text that came from outside (daemon messages, transport errors). */
export function redact(text: string, token?: string): string {
  if (token !== undefined && token !== '') text = text.split(token).join('[REDACTED]');
  return text.replace(/Bearer\s+\S+/gi, 'Bearer [REDACTED]');
}

/** A copy of an error for a `cause` chain: name, message (credential removed), `code`/`kind` and a sanitized cause. Never the request, headers or original object. */
export function sanitizeCause(err: unknown, token?: string, depth = 0): Error | undefined {
  if (err === undefined || err === null) return undefined;
  let msg: string;
  try {
    msg = err instanceof Error ? err.message : typeof err === 'string' ? err : `non-error value (${typeof err})`;
  } catch {
    msg = 'unreadable error';
  }
  if (token !== undefined && token !== '') msg = msg.split(token).join('[REDACTED]');
  msg = msg.replace(/Bearer\s+\S+/gi, 'Bearer [REDACTED]');
  const inner = depth < 3 && err instanceof Error ? sanitizeCause((err as { cause?: unknown }).cause, token, depth + 1) : undefined;
  const opts = inner ? { cause: inner } : undefined;
  const out = err instanceof TransportFailure ? new TransportFailure(err.kind, msg, opts) : new Error(msg, opts);
  if (err instanceof Error) {
    out.name = err.name;
    const code = (err as { code?: unknown }).code;
    if (typeof code === 'string' && /^[A-Z0-9_]{1,64}$/.test(code)) (out as { code?: string }).code = code;
  }
  return out;
}

/** The request pipeline: loopback policy, credential, idempotency, retry, error mapping. No resource knowledge. */
export class HttpCore {
  readonly #base: URL;
  readonly #token: ((timeoutMs: number, signal?: AbortSignal) => Promise<string>) | undefined;
  readonly #transport: Transport;
  readonly #timeoutMs: number;
  readonly #retry: ResolvedRetry;
  readonly #compat: 'lazy' | 'manual';
  readonly #maxResponseBytes: number;
  #compatible: Promise<void> | undefined;

  constructor(opts: CoreOptions) {
    assertSupportedEnvironment();
    if (opts.token !== undefined && opts.tokenProvider !== undefined) {
      throw new ConfigurationError('give either token or tokenProvider, not both');
    }
    this.#base = parseBaseUrl(opts.baseUrl, opts.allowNonLoopback === true);
    const timeout = opts.timeoutMs ?? 30_000;
    if (!Number.isFinite(timeout) || timeout <= 0) throw new ConfigurationError('timeoutMs must be a positive number');
    this.#timeoutMs = timeout;
    this.#retry = resolveRetry(opts.retry);
    this.#transport = opts.transport ?? new NodeFetchTransport();
    this.#compat = opts.compatibility ?? 'lazy';
    this.#maxResponseBytes = opts.maxResponseBytes ?? 16 * 1024 * 1024;
    if (opts.token !== undefined) {
      const t = new Secret(opts.token);
      try {
        assertTokenShape(opts.token);
      } catch (e) {
        throw new ConfigurationError((e as Error).message);
      }
      this.#token = async () => t.reveal();
    } else if (opts.tokenProvider !== undefined) {
      const p = opts.tokenProvider;
      this.#token = async (timeoutMs, signal) => {
        let v: unknown;
        try {
          v = await waitFor(Promise.resolve().then(p), timeoutMs, signal);
        } catch (e) {
          if (e instanceof TokenWaitEnded) {
            if (e.kind === 'aborted') throw e;
            throw new ConfigurationError(`tokenProvider did not answer within ${timeoutMs} ms`);
          }
          // the provider's own error is not chained: it could carry the credential it was handling
          throw new ConfigurationError(`tokenProvider failed (${e instanceof Error ? e.name : typeof e})`);
        }
        try {
          assertTokenShape(v);
        } catch (e) {
          throw new ConfigurationError((e as Error).message);
        }
        return v;
      };
    }
  }

  get baseUrl(): string {
    return this.#base.origin;
  }

  get hasCredential(): boolean {
    return this.#token !== undefined;
  }

  /** Builds and runs one catalogued operation. */
  async call<T>(operationId: OperationId, params: CallParams = {}, options: CallOptions = {}): Promise<T> {
    const op = OPERATIONS[operationId];
    if (operationId !== 'health') await this.ensureCompatible(options.signal);
    const headers: Record<string, string> = { ...(params.headers ?? {}) };
    if (op.idempotencyKey) {
      const key = options.idempotencyKey ?? `kwsdk-${randomUUID()}`;
      if (!KEY_RE.test(key)) {
        throw new ConfigurationError('idempotencyKey must be 1-128 characters of A-Z a-z 0-9 . _ : -');
      }
      headers['Idempotency-Key'] = key;
    } else if (options.idempotencyKey !== undefined) {
      throw new ConfigurationError(`operation ${operationId} does not honour an idempotency key`);
    }
    const prepared: PreparedCall = {
      operationId,
      method: op.method,
      pathAndQuery: fillPath(op.path, params.path) + buildQuery(params.query),
      headers,
      anonymousOk: op.auth === 'none',
      anonymous: op.auth === 'none',
    };
    if (params.body !== undefined) prepared.body = JSON.stringify(params.body);
    const res = await this.execute(prepared, options);
    return res.body as T;
  }

  /** Runs `health` once per client and verifies the API generation. Cached on success. */
  ensureCompatible(signal?: AbortSignal): Promise<void> {
    if (this.#compat === 'manual') return Promise.resolve();
    if (!this.#compatible) {
      const p = this.checkCompatibility(signal ? { signal } : {});
      this.#compatible = p;
      p.catch(() => {
        if (this.#compatible === p) this.#compatible = undefined; // a failed check is retried by the next call
      });
    }
    return this.#compatible;
  }

  async checkCompatibility(options: CallOptions = {}): Promise<void> {
    const h = await this.call<{ api_version?: unknown }>('health', {}, options);
    if (h.api_version !== SUPPORTED_API) {
      throw new IncompatibleDaemonError(SUPPORTED_API, typeof h.api_version === 'string' ? h.api_version : undefined);
    }
  }

  /** Runs a prepared request through retry and error mapping; returns the parsed success body. */
  async execute(p: PreparedCall, options: CallOptions = {}): Promise<{ status: number; body: unknown }> {
    const rule = operationRetryRule(p.operationId);
    const mutating = p.operationId !== undefined ? isMutating(rule) : p.method !== 'GET';
    const key = p.headers['Idempotency-Key'];
    const maxAttempts = mayRetryOperation(rule, key !== undefined) ? this.#retry.maxAttempts : 1;
    const operation = p.operationId ?? `${p.method} ${p.pathAndQuery.split('?')[0]}`;
    const { signal } = options;
    const timeoutMs = options.timeoutMs ?? this.#timeoutMs;
    let maybeDelivered = false;
    let deliveredReason: UnknownOutcomeReason = 'connection_lost'; // why an earlier attempt may have been delivered
    let lastApiError: KaiwenError | undefined;
    let token: string | undefined;
    // a write is never repeated under another credential; a paginated read must not change principal mid-walk
    const scope = options.credentialScope ?? new CredentialScope();
    const strict = mutating || options.credentialScope !== undefined;
    const clean = (c: unknown): Error | undefined => sanitizeCause(c, token);

    const unknown = (reason: UnknownOutcomeReason, extra: { apiError?: KaiwenError; cause?: unknown } = {}) =>
      new UnknownOutcomeError({
        reason,
        operationId: operation,
        idempotencyKey: key,
        resolvableByRepeat: key !== undefined && rule === 'same_idempotency_key',
        ...(lastApiError ? { apiError: lastApiError } : {}),
        ...extra,
        ...(extra.cause === undefined || extra.cause instanceof KaiwenSdkError ? {} : { cause: clean(extra.cause) }),
      });
    // `preserve`: the abort or a failure came while waiting to retry, so the earlier unknown outcome keeps its own reason
    const aborted = (cause?: unknown, preserve = false): KaiwenTransportError =>
      mutating && maybeDelivered
        ? unknown(preserve ? deliveredReason : 'aborted', { cause: clean(cause) })
        : new RequestAbortedError(maybeDelivered ? 'request aborted by the caller' : 'request aborted before it was sent', cause === undefined ? undefined : { cause: clean(cause) });
    const stopForCredential = (what: string, cause?: unknown): KaiwenTransportError | CredentialContinuityError => {
      const stop = new CredentialContinuityError(
        `${what}; the ${mutating ? 'write' : 'paginated read'} ${operation} was not repeated under another credential`,
        { cause: clean(cause), prior: lastApiError },
      );
      return mutating && maybeDelivered ? unknown(deliveredReason, { cause: stop }) : stop;
    };
    const malformed = (what: string, cause?: unknown): KaiwenTransportError =>
      mutating
        ? unknown('malformed_response', { cause })
        : new ProtocolError(`daemon response is not the documented shape (${what})`, cause === undefined ? undefined : { cause: clean(cause) });

    for (let attempt = 1; ; attempt++) {
      if (signal?.aborted) throw aborted(signal.reason, attempt > 1);

      const headers: Record<string, string> = { accept: 'application/json', 'user-agent': `${SDK_NAME}/${SDK_VERSION}`, ...p.headers };
      for (const [k, v] of Object.entries(headers)) {
        if (!/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(k) || !/^[\t\x20-\x7e]*$/.test(v)) {
          throw new ConfigurationError(`header ${JSON.stringify(k)} has an invalid name or value (ASCII only); nothing was sent`);
        }
      }
      if (p.body !== undefined && !('content-type' in lowerKeys(headers))) headers['content-type'] = 'application/json';
      if (!p.anonymous) {
        if (this.#token) {
          try {
            token = await this.#token(timeoutMs, signal);
          } catch (e) {
            if (e instanceof TokenWaitEnded) throw aborted(e.reason, attempt > 1);
            if (strict && scope.established) throw stopForCredential('the credential could not be read again', e);
            throw e;
          }
          if (strict && !scope.accept(token)) throw stopForCredential('the token provider returned a different credential');
          headers['authorization'] = `Bearer ${token}`;
        } else if (!p.anonymousOk) throw new ConfigurationError('this operation needs a credential: pass token or tokenProvider');
      }

      let res;
      try {
        res = await this.#transport.send({
          method: p.method,
          url: this.#base.origin + p.pathAndQuery,
          headers,
          ...(p.body !== undefined ? { body: p.body } : {}),
          ...(signal ? { signal } : {}),
          timeoutMs,
          maxResponseBytes: this.#maxResponseBytes,
        });
      } catch (err) {
        const f = err instanceof TransportFailure ? err : new TransportFailure('connection_lost', 'transport failed', { cause: err });
        const fc = sanitizeCause(f, token)!;
        if (f.kind !== 'connect_failed') {
          maybeDelivered = true;
          deliveredReason = f.kind === 'timeout' ? 'timeout' : 'connection_lost';
        }
        if (f.kind === 'aborted') throw aborted(f.cause);
        if (f.kind === 'response_too_large') throw malformed('response too large', f);
        if (attempt < maxAttempts) {
          try {
            await this.#retry.sleep(backoffDelay(attempt, this.#retry), signal);
          } catch (e) {
            throw aborted(e, true);
          }
          continue;
        }
        // once any attempt of a write may have been delivered, nothing later can promise it was not applied
        if (f.kind === 'connect_failed' && mutating && maybeDelivered) throw unknown(deliveredReason, { cause: fc });
        if (f.kind === 'connect_failed') throw new DaemonUnavailableError(`${fc.message}; is the daemon running at ${this.#base.origin}?`, { cause: fc });
        if (f.kind === 'timeout') throw mutating ? unknown('timeout', { cause: fc }) : new RequestTimeoutError(fc.message, { cause: fc });
        throw mutating ? unknown('connection_lost', { cause: fc }) : new ConnectionLostError(fc.message, { cause: fc });
      }

      if (res.status >= 200 && res.status < 300) {
        if (res.body === '') return { status: res.status, body: undefined };
        try {
          return { status: res.status, body: JSON.parse(res.body) as unknown };
        } catch (e) {
          maybeDelivered = true;
          throw malformed('success body is not JSON', e);
        }
      }

      const parsed = res.status >= 400 ? parseErrorBody(res.body) : undefined;
      if (!parsed) {
        maybeDelivered = true;
        throw malformed(`status ${res.status} without the documented error body`);
      }

      const retryAfterMs = parseRetryAfter(res.headers['retry-after']);
      const apiError = makeKaiwenError({
        ...parsed,
        message: redact(parsed.message, token),
        field: typeof parsed.field === 'string' ? redact(parsed.field, token) : null,
        items: parsed.items ? parsed.items.map((i) => redact(i, token)) : null,
        status: res.status,
        retryAfterMs,
      });
      lastApiError = apiError;
      const cls = classifyErrorResponse(res.status, parsed.code);
      if (cls !== 'never' && attempt < maxAttempts && (retryAfterMs === undefined || retryAfterMs <= this.#retry.maxRetryAfterMs)) {
        if (cls === 'idempotent_only') {
          maybeDelivered = true; // 500/504: the write may have been applied; 429/503: nothing was admitted
          deliveredReason = parsed.code === 'TIMEOUT' ? 'server_timeout' : 'server_internal';
        }
        try {
          await this.#retry.sleep(retryAfterMs ?? backoffDelay(attempt, this.#retry), signal);
        } catch (e) {
          throw aborted(e, true);
        }
        continue;
      }

      if (mutating) {
        // only a catalogued code on its catalogued status with outcome_unknown=false proves the write was not applied;
        // an unknown code, a status/code mismatch or any 5xx without that proof leaves the outcome open
        const info = apiError.catalogue;
        const definitive = info !== undefined && info.status === res.status && !info.outcomeUnknown;
        if (maybeDelivered || !definitive) {
          const reason: UnknownOutcomeReason = maybeDelivered
            ? deliveredReason
            : res.status >= 500
              ? parsed.code === 'TIMEOUT'
                ? 'server_timeout'
                : 'server_internal'
              : 'unrecognised_response';
          throw unknown(reason, { apiError, cause: apiError });
        }
      }
      throw apiError;
    }
  }
}

function lowerKeys(h: Record<string, string>): Record<string, true> {
  const o: Record<string, true> = {};
  for (const k of Object.keys(h)) o[k.toLowerCase()] = true;
  return o;
}

export { ERROR_CODES };

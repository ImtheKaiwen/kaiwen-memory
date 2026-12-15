import { TransportFailure } from './errors.js';

export interface TransportRequest {
  readonly method: string;
  /** Absolute URL, already validated against the loopback policy. */
  readonly url: string;
  readonly headers: Readonly<Record<string, string>>;
  readonly body?: string;
  /** The caller's signal. */
  readonly signal?: AbortSignal;
  /** Deadline for this single attempt. */
  readonly timeoutMs: number;
  readonly maxResponseBytes: number;
}

export interface TransportResponse {
  readonly status: number;
  /** Header names lower-cased. */
  readonly headers: Readonly<Record<string, string>>;
  readonly body: string;
}

/**
 * The seam under the SDK. An implementation sends one HTTP request and returns the complete response,
 * or throws `TransportFailure` (`connect_failed` only when it is certain nothing was sent).
 * It must not follow redirects, retry, or add credentials: the SDK does all of that.
 * Only `NodeFetchTransport` ships; a platform adapter needs its own security review (ADR-0055 is Proposed).
 */
export interface Transport {
  send(request: TransportRequest): Promise<TransportResponse>;
}

const CONNECT_CODES = new Set([
  'ECONNREFUSED',
  'ENOTFOUND',
  'EAI_AGAIN',
  'EHOSTUNREACH',
  'ENETUNREACH',
  'EADDRNOTAVAIL',
  'EACCES',
  'UND_ERR_CONNECT_TIMEOUT',
]);

function causeCode(err: unknown): string | undefined {
  let cur: any = err;
  for (let i = 0; i < 5 && cur; i++) {
    if (typeof cur.code === 'string') return cur.code;
    // AggregateError (dual-stack connect failures) wraps one error per address
    if (Array.isArray(cur.errors) && cur.errors.length > 0) {
      const codes = cur.errors.map((e: any) => e?.code);
      if (codes.every((c: unknown) => typeof c === 'string' && CONNECT_CODES.has(c))) return codes[0];
    }
    cur = cur.cause;
  }
  return undefined;
}

/** Node transport: the global `fetch` (undici) to the loopback daemon. */
export class NodeFetchTransport implements Transport {
  readonly #fetch: typeof fetch;
  constructor(fetchImpl: typeof fetch = globalThis.fetch) {
    this.#fetch = fetchImpl;
  }

  async send(req: TransportRequest): Promise<TransportResponse> {
    const timeoutSignal = AbortSignal.timeout(req.timeoutMs);
    const signal = req.signal ? AbortSignal.any([req.signal, timeoutSignal]) : timeoutSignal;
    try {
      const init: RequestInit = {
        method: req.method,
        headers: req.headers as Record<string, string>,
        redirect: 'error', // never forward a bearer token to a redirect target
        signal,
      };
      if (req.body !== undefined) init.body = req.body;
      const res = await this.#fetch(req.url, init);
      const body = await readBounded(res, req.maxResponseBytes);
      const headers: Record<string, string> = {};
      res.headers.forEach((v, k) => {
        headers[k.toLowerCase()] = v;
      });
      return { status: res.status, headers, body };
    } catch (err) {
      if (err instanceof TransportFailure) throw err;
      if (req.signal?.aborted) throw new TransportFailure('aborted', 'request aborted by the caller', { cause: err });
      if (timeoutSignal.aborted) throw new TransportFailure('timeout', `no complete response within ${req.timeoutMs} ms`, { cause: err });
      const code = causeCode(err);
      if (code !== undefined && CONNECT_CODES.has(code)) {
        throw new TransportFailure('connect_failed', `cannot connect to the daemon (${code})`, { cause: err });
      }
      throw new TransportFailure('connection_lost', `the request failed (connection error, or the request could not be sent); it may have been delivered${code ? ` (${code})` : ''}`, { cause: err });
    }
  }
}

async function readBounded(res: Response, max: number): Promise<string> {
  const declared = Number(res.headers.get('content-length'));
  if (Number.isFinite(declared) && declared > max) {
    await res.body?.cancel().catch(() => undefined);
    throw new TransportFailure('response_too_large', `response of ${declared} bytes exceeds the limit of ${max}`);
  }
  if (!res.body) return '';
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > max) {
      await reader.cancel().catch(() => undefined);
      throw new TransportFailure('response_too_large', `response exceeds the limit of ${max} bytes`);
    }
    chunks.push(value);
  }
  return new TextDecoder('utf-8').decode(Buffer.concat(chunks));
}

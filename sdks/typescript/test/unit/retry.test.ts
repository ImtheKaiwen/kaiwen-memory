import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { KaiwenMemory, ConflictError, ForbiddenError, InvalidArgumentError, UnknownOutcomeError, RequestAbortedError, DaemonUnavailableError, QueueFullError, RateLimitedError, ConfigurationError } from '../../src/index.js';
import { OPERATIONS } from '../../src/generated/catalogue.js';
import { classifyErrorResponse, mayRetryOperation, parseRetryAfter, backoffDelay, resolveRetry } from '../../src/retry.js';
import { matchOperation } from '../../src/core.js';
import { apiError, fail, json, MockTransport } from '../helpers/mock-transport.js';

const MEM = json(201, { memory: { id: 'm1', revision: 1 }, replayed: false });
const sleeps: number[] = [];
const retry = (extra: Record<string, unknown> = {}) => ({ maxAttempts: 4, sleep: async (ms: number) => void sleeps.push(ms), random: () => 0.5, ...extra });

function mk(steps: ConstructorParameters<typeof MockTransport>[0], r: any = retry()) {
  sleeps.length = 0;
  const t = new MockTransport(steps);
  return { t, c: new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual', retry: r }) };
}

describe('retry decision table (mock)', () => {
  it('is derived from the catalogue: only safe, same_idempotency_key and natural_key are ever retryable', () => {
    const cat = JSON.parse(readFileSync(new URL('../../../../contracts/api-catalogue.json', import.meta.url), 'utf8'));
    for (const o of cat.operations) {
      const retryable = mayRetryOperation(OPERATIONS[o.operation_id as keyof typeof OPERATIONS].retry, true);
      expect(retryable, o.operation_id).toBe(['safe', 'same_idempotency_key', 'natural_key'].includes(o.retry));
    }
  });

  it('classifies error answers from the catalogue and never by status alone', () => {
    expect(classifyErrorResponse(503, 'QUEUE_FULL')).toBe('backoff');
    expect(classifyErrorResponse(429, 'RATE_LIMITED')).toBe('backoff');
    expect(classifyErrorResponse(504, 'TIMEOUT')).toBe('idempotent_only');
    expect(classifyErrorResponse(500, 'INTERNAL')).toBe('idempotent_only');
    expect(classifyErrorResponse(429, 'QUOTA_EXCEEDED')).toBe('never'); // after_change
    expect(classifyErrorResponse(409, 'CONFLICT')).toBe('never');
    expect(classifyErrorResponse(403, 'FORBIDDEN')).toBe('never');
    expect(classifyErrorResponse(400, 'INVALID_ARGUMENT')).toBe('never');
    expect(classifyErrorResponse(503, 'WHO_KNOWS')).toBe('never');
    expect(classifyErrorResponse(504, 'QUEUE_FULL')).toBe('never'); // status/code mismatch
  });

  it('parses Retry-After seconds and dates', () => {
    expect(parseRetryAfter('3')).toBe(3000);
    expect(parseRetryAfter('0')).toBe(0);
    expect(parseRetryAfter(undefined)).toBeUndefined();
    expect(parseRetryAfter('garbage')).toBeUndefined();
    const now = Date.parse('2026-01-01T00:00:00Z');
    expect(parseRetryAfter('Thu, 01 Jan 2026 00:00:05 GMT', now)).toBe(5000);
    expect(parseRetryAfter('Wed, 31 Dec 2025 23:59:00 GMT', now)).toBe(0);
  });

  it('backoff is bounded and exponential with jitter', () => {
    const r = resolveRetry({ baseDelayMs: 100, maxDelayMs: 500, random: () => 0.999 });
    expect(backoffDelay(1, r)).toBeLessThan(100);
    expect(backoffDelay(3, r)).toBeLessThan(400);
    expect(backoffDelay(9, r)).toBeLessThan(500);
    expect(() => resolveRetry({ maxAttempts: 0 })).toThrow(RangeError);
  });

  it('matches concrete paths to catalogue operations', () => {
    expect(matchOperation('PATCH', '/v1/workspaces/ws_1/memories/mem_2')).toBe('update_memory');
    expect(matchOperation('POST', '/v1/workspaces/ws_1/consents/revoke')).toBe('revoke_consent');
    expect(matchOperation('GET', '/v1/workspaces/ws_1/consents')).toBe('list_consents');
    expect(matchOperation('GET', '/v1/nope')).toBeUndefined();
  });
});

describe('retry behaviour (mock)', () => {
  it('retries a create 503 -> 429 -> success with the SAME Idempotency-Key and honours Retry-After', async () => {
    const { c, t } = mk([apiError(503, 'QUEUE_FULL', {}, { 'retry-after': '2' }), apiError(429, 'RATE_LIMITED', {}, { 'retry-after': '1' }), MEM]);
    const r = await c.memories.create('ws', { title: 'x' });
    expect(r.memory.id).toBe('m1');
    expect(t.requests).toHaveLength(3);
    const keys = t.requests.map((q) => q.headers['Idempotency-Key']);
    expect(keys[0]).toMatch(/^kwsdk-[0-9a-f-]{36}$/);
    expect(new Set(keys).size).toBe(1);
    expect(sleeps).toEqual([2000, 1000]);
  });

  it('a new logical call gets a new key; a caller key is used verbatim for every attempt', async () => {
    const { c, t } = mk([fail('connection_lost'), MEM, MEM]);
    await c.memories.create('ws', { title: 'a' }, { idempotencyKey: 'my-key:1' });
    await c.memories.create('ws', { title: 'b' });
    expect(t.requests.map((q) => q.headers['Idempotency-Key'])).toEqual(['my-key:1', 'my-key:1', expect.stringMatching(/^kwsdk-/)]);
    expect(t.requests[0]!.headers['Idempotency-Key']).not.toBe(t.requests[2]!.headers['Idempotency-Key']);
  });

  it('rejects an invalid idempotency key and a key on an operation that has none', async () => {
    const { c } = mk([MEM]);
    await expect(c.memories.create('ws', { title: 'a' }, { idempotencyKey: 'bad key!' })).rejects.toThrow(ConfigurationError);
    await expect(c.memories.get('ws', 'm', { idempotencyKey: 'k' })).rejects.toThrow(/does not honour/);
  });

  it('retries 500/504 for an idempotent write, then raises UnknownOutcome with the key', async () => {
    const { c, t } = mk([apiError(504, 'TIMEOUT'), apiError(500, 'INTERNAL'), apiError(504, 'TIMEOUT'), apiError(504, 'TIMEOUT')]);
    const err = await c.memories.create('ws', { title: 'x' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('server_timeout');
    expect(t.requests).toHaveLength(4);
    expect(new Set(t.requests.map((q) => q.headers['Idempotency-Key'])).size).toBe(1);
    expect(err.idempotencyKey).toBe(t.requests[0]!.headers['Idempotency-Key']);
  });

  it('retries 500/504 for a read, and surfaces the last error as an ordinary one', async () => {
    const { c, t } = mk([apiError(504, 'TIMEOUT'), apiError(500, 'INTERNAL'), json(200, { id: 'm', revision: 1 })]);
    expect(await c.memories.get('ws', 'm')).toMatchObject({ id: 'm' });
    expect(t.requests).toHaveLength(3);
  });

  it('retries 429/503 on reads and gives up after maxAttempts with the daemon error', async () => {
    const { c, t } = mk([apiError(503, 'QUEUE_FULL')], retry({ maxAttempts: 3 }));
    await expect(c.memories.get('ws', 'm')).rejects.toBeInstanceOf(QueueFullError);
    expect(t.requests).toHaveLength(3);
    const m2 = mk([apiError(429, 'RATE_LIMITED')], retry({ maxAttempts: 2 }));
    await expect(m2.c.memories.get('ws', 'm')).rejects.toBeInstanceOf(RateLimitedError);
  });

  it('does not retry when Retry-After exceeds the cap', async () => {
    const { c, t } = mk([apiError(503, 'QUEUE_FULL', {}, { 'retry-after': '3600' })]);
    await expect(c.memories.get('ws', 'm')).rejects.toBeInstanceOf(QueueFullError);
    expect(t.requests).toHaveLength(1);
  });

  it.each([
    ['CONFLICT', 409, ConflictError],
    ['FORBIDDEN', 403, ForbiddenError],
    ['INVALID_ARGUMENT', 400, InvalidArgumentError],
  ] as const)('never retries %s even on a retryable operation', async (code, status, Cls) => {
    const { c, t } = mk([apiError(status, code)]);
    await expect(c.memories.update('ws', 'm', 1, { title: 'x' })).rejects.toBeInstanceOf(Cls);
    expect(t.requests).toHaveLength(1);
  });

  it('never retries operations whose catalogue rule is never (checkpoint create, compile, redact, consent revoke)', async () => {
    const calls: Array<(c: KaiwenMemory) => Promise<unknown>> = [
      (c) => c.checkpoints.create('ws', { session_id: 's', task: 't' }),
      (c) => c.context.compile('ws', { session_id: 's' }),
      (c) => c.redactions.plan('ws', { memory_ids: ['m'] }),
      (c) => c.consent.revoke('ws', { principal_id: 'p', client: 'c', conversation: 'a' }),
      (c) => c.sessions.create('ws', { client_type: 'x' }),
    ];
    for (const call of calls) {
      for (const step of [apiError(503, 'QUEUE_FULL'), apiError(504, 'TIMEOUT'), fail('connection_lost'), fail('connect_failed'), fail('timeout')]) {
        const { c, t } = mk([step as never]);
        await expect(call(c)).rejects.toBeInstanceOf(Error);
        expect(t.requests, String(call)).toHaveLength(1);
        expect(t.requests[0]!.headers['Idempotency-Key']).toBeUndefined();
      }
    }
  });

  it('retries a safe POST (search) and reads on transport failures; connection refused ends as DaemonUnavailable', async () => {
    const { c, t } = mk([fail('connection_lost'), fail('timeout'), json(200, { items: [] })]);
    expect(await c.search.page('ws', { query: 'q' })).toEqual({ items: [] });
    expect(t.requests).toHaveLength(3);
    const r = mk([fail('connect_failed')]);
    await expect(r.c.workspaces.list()).rejects.toBeInstanceOf(DaemonUnavailableError);
    expect(r.t.requests).toHaveLength(4);
  });

  it('retry: false disables everything', async () => {
    const { c, t } = mk([apiError(503, 'QUEUE_FULL'), MEM], false);
    await expect(c.memories.create('ws', { title: 'x' })).rejects.toBeInstanceOf(QueueFullError);
    expect(t.requests).toHaveLength(1);
  });

  it('raw requests without a key are not retried when the rule needs one', async () => {
    const { HttpCore } = await import('../../src/core.js');
    const t = new MockTransport([apiError(503, 'QUEUE_FULL'), MEM]);
    const core = new HttpCore({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, retry: retry() });
    await expect(core.execute({ operationId: 'create_memory', method: 'POST', pathAndQuery: '/v1/workspaces/w/memories', headers: {}, body: '{}', anonymousOk: true, anonymous: false })).rejects.toBeInstanceOf(QueueFullError);
    expect(t.requests).toHaveLength(1);
  });

  it('keeps the same body bytes across retries', async () => {
    const { c, t } = mk([fail('timeout'), MEM]);
    await c.memories.create('ws', { title: 'same', content: 'body' });
    expect(t.requests[0]!.body).toBe(t.requests[1]!.body);
  });
});

describe('timeouts and cancellation (mock)', () => {
  it('passes the per-attempt timeout to the transport', async () => {
    const { c, t } = mk([json(200, { id: 'm' })]);
    await c.memories.get('ws', 'm', { timeoutMs: 1234 });
    expect(t.requests[0]!.timeoutMs).toBe(1234);
  });

  it('an already-aborted signal sends nothing and is not an unknown outcome', async () => {
    const { c, t } = mk([MEM]);
    const ac = new AbortController();
    ac.abort();
    const err = await c.memories.create('ws', { title: 'x' }, { signal: ac.signal }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(RequestAbortedError);
    expect(err).not.toBeInstanceOf(UnknownOutcomeError);
    expect(t.requests).toHaveLength(0);
  });

  it('aborting a write in flight is UnknownOutcome("aborted"); aborting a read is RequestAborted', async () => {
    const ac = new AbortController();
    const slow = (req: any) => new Promise<never>((_r, rej) => req.signal.addEventListener('abort', () => rej(fail('aborted')), { once: true }));
    const w = mk([slow as never]);
    const p = w.c.memories.create('ws', { title: 'x' }, { signal: ac.signal }).then(() => undefined, (e) => e);
    await new Promise((r) => setTimeout(r, 5));
    ac.abort();
    const err = await p;
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('aborted');
    expect(err.message).toMatch(/may have been applied/);

    const ac2 = new AbortController();
    const r = mk([slow as never]);
    const p2 = r.c.memories.get('ws', 'm', { signal: ac2.signal }).then(() => undefined, (e) => e);
    await new Promise((x) => setTimeout(x, 5));
    ac2.abort();
    expect(await p2).toBeInstanceOf(RequestAbortedError);
  });

  it('aborting during the backoff after a possibly-delivered attempt of a write is still unknown', async () => {
    const ac = new AbortController();
    const { c } = mk([fail('timeout'), MEM], retry({ sleep: async () => { ac.abort(); throw ac.signal.reason; } }));
    const err = await c.memories.create('ws', { title: 'x' }, { signal: ac.signal }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('timeout'); // the prior unknown outcome is preserved, not replaced by the abort
  });

  it('aborting during the backoff after a certain non-delivery (503) is not unknown', async () => {
    const ac = new AbortController();
    const { c } = mk([apiError(503, 'QUEUE_FULL'), MEM], retry({ sleep: async () => { ac.abort(); throw ac.signal.reason; } }));
    const err = await c.memories.create('ws', { title: 'x' }, { signal: ac.signal }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(RequestAbortedError);
  });
});

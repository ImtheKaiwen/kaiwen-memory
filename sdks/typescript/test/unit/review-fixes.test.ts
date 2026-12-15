// Regression tests for the independent review of 0268f59 (all scripted-transport tests are (mock)).
import { describe, expect, it } from 'vitest';
import { ConfigurationError, DaemonUnavailableError, KaiwenMemory, KaiwenError, QueueFullError, RateLimitedError, UnknownOutcomeError, ConflictError } from '../../src/index.js';
import { apiError, fail, json, MockTransport } from '../helpers/mock-transport.js';

const retry = { maxAttempts: 3, sleep: async () => undefined, random: () => 0.5 };
function mk(steps: ConstructorParameters<typeof MockTransport>[0]) {
  const t = new MockTransport(steps);
  return { t, c: new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual', retry }) };
}
const create = (c: KaiwenMemory) => c.memories.create('ws', { title: 'x' }).then(() => undefined, (e) => e);

describe('unknown outcome survives later attempts (mock)', () => {
  it('1: reset, then 503 on a write is UnknownOutcome, not QueueFull', async () => {
    const { c } = mk([fail('connection_lost'), apiError(503, 'QUEUE_FULL'), apiError(503, 'QUEUE_FULL')]);
    const err = await create(c);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err).not.toBeInstanceOf(QueueFullError);
    expect(err.reason).toBe('connection_lost');
    expect(err.apiError).toBeInstanceOf(QueueFullError);
    expect(err.resolvableByRepeat).toBe(true);
  });
  it('1: timeout, then 429 / CONFLICT also stay unknown, with the earlier reason', async () => {
    const e1 = await create(mk([fail('timeout'), apiError(429, 'RATE_LIMITED'), apiError(429, 'RATE_LIMITED')]).c);
    expect(e1).toBeInstanceOf(UnknownOutcomeError);
    expect(e1.reason).toBe('timeout');
    expect(e1.apiError).toBeInstanceOf(RateLimitedError);
    const e2 = await create(mk([fail('timeout'), apiError(409, 'CONFLICT')]).c);
    expect(e2).toBeInstanceOf(UnknownOutcomeError);
    expect(e2.apiError).toBeInstanceOf(ConflictError);
  });
  it('1: 504 then 503 keeps the server reason of the earlier attempt', async () => {
    const e = await create(mk([apiError(504, 'TIMEOUT'), apiError(503, 'QUEUE_FULL'), apiError(503, 'QUEUE_FULL')]).c);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
    expect(e.reason).toBe('server_timeout');
  });
  it('1: without an earlier delivery a 503 stays definitive (nothing admitted)', async () => {
    const e = await create(mk([apiError(503, 'QUEUE_FULL')]).c);
    expect(e).toBeInstanceOf(QueueFullError);
  });
  it('2: reset, then connection refused on a write is UnknownOutcome, not DaemonUnavailable', async () => {
    const e = await create(mk([fail('connection_lost'), fail('connect_failed'), fail('connect_failed')]).c);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
    expect(e).not.toBeInstanceOf(DaemonUnavailableError);
    expect(e.reason).toBe('connection_lost');
  });
  it('2: refused from the start (nothing ever sent) stays DaemonUnavailable; a read after a reset too', async () => {
    expect(await create(mk([fail('connect_failed')]).c)).toBeInstanceOf(DaemonUnavailableError);
    const { c } = mk([fail('connection_lost'), fail('connect_failed'), fail('connect_failed')]);
    expect(await c.me().then(() => undefined, (x) => x)).toBeInstanceOf(DaemonUnavailableError);
  });
  it('3: a 502 with an unknown code on a POST is UnknownOutcome; on a read it is an ordinary error', async () => {
    const e = await create(mk([apiError(502, 'BAD_GATEWAY_FROM_THE_FUTURE')]).c);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
    expect(e.reason).toBe('server_internal');
    expect(e.apiError).toBeInstanceOf(KaiwenError);
    const r = await mk([apiError(502, 'BAD_GATEWAY_FROM_THE_FUTURE')]).c.me().then(() => undefined, (x) => x);
    expect(r).toBeInstanceOf(KaiwenError);
    expect(r).not.toBeInstanceOf(UnknownOutcomeError);
  });
  it('3: a catalogue code with the wrong status >= 500 is also unknown on a write', async () => {
    const e = await create(mk([apiError(500, 'QUEUE_FULL')]).c);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
  });
});

describe('operation header and idempotency key (mock)', () => {
  const op = { id: '00000000000000000000000000000001', tool: 'memory_remember', client: 'c', conversation: 'ab' };
  it('4: a different idempotency key with an operation is refused before sending', async () => {
    const { c, t } = mk([json(201, { memory: {}, replayed: false })]);
    await expect(c.memories.create('ws', { title: 'x' }, { operation: op, idempotencyKey: 'other' })).rejects.toBeInstanceOf(ConfigurationError);
    await expect(c.memories.update('ws', 'm', 1, { title: 'x' }, { operation: op, idempotencyKey: 'other' })).rejects.toBeInstanceOf(ConfigurationError);
    expect(t.requests).toHaveLength(0);
    await c.memories.create('ws', { title: 'x' }, { operation: op, idempotencyKey: `mcpop-${op.id}` });
    expect(t.requests[0]!.headers['Idempotency-Key']).toBe(`mcpop-${op.id}`);
  });
  it('4: non-ASCII operation fields are \\u-escaped and still the same JSON', async () => {
    const { c, t } = mk([json(201, { memory: {}, replayed: false })]);
    await c.memories.create('ws', { title: 'x' }, { operation: { ...op, client: 'çlient-é' } });
    const h = t.requests[0]!.headers['Kaiwen-Operation']!;
    expect(/^[\x20-\x7e]*$/.test(h)).toBe(true);
    expect(JSON.parse(h).client).toBe('çlient-é');
  });
  it('5: an invalid header value is a ConfigurationError before anything is sent', async () => {
    const { HttpCore } = await import('../../src/core.js');
    const t = new MockTransport([json(200, {})]);
    const core = new HttpCore({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, retry: false });
    await expect(core.execute({ operationId: 'me', method: 'GET', pathAndQuery: '/v1/me', headers: { 'X-Bad': 'caf\u00e9' }, anonymousOk: false, anonymous: false })).rejects.toBeInstanceOf(ConfigurationError);
    await expect(core.execute({ operationId: 'me', method: 'GET', pathAndQuery: '/v1/me', headers: { 'X Bad': 'v' }, anonymousOk: false, anonymous: false })).rejects.toBeInstanceOf(ConfigurationError);
    expect(t.requests).toHaveLength(0);
  });
});

describe('path parameters (mock)', () => {
  it.each(['.', '..', ''])('6: %j is refused', async (bad) => {
    const { c, t } = mk([json(200, {})]);
    await expect(c.memories.get('ws', bad)).rejects.toBeInstanceOf(ConfigurationError);
    await expect(c.memories.get(bad, 'm')).rejects.toBeInstanceOf(ConfigurationError);
    expect(t.requests).toHaveLength(0);
  });
});

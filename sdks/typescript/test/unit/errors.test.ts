import { describe, expect, it } from 'vitest';
import {
  AlreadyExistsError,
  ConflictError,
  ConnectionLostError,
  DaemonUnavailableError,
  ForbiddenError,
  IdempotencyMismatchError,
  InternalServerError,
  InvalidArgumentError,
  KaiwenError,
  KaiwenMemory,
  NotFoundError,
  PayloadTooLargeError,
  ProtocolError,
  QueueFullError,
  RateLimitedError,
  RequestTimeoutError,
  ServerTimeoutError,
  UnauthenticatedError,
  UnknownOutcomeError,
} from '../../src/index.js';
import { ERROR_CODES } from '../../src/generated/catalogue.js';
import { apiError, fail, MockTransport, noSleep } from '../helpers/mock-transport.js';

function c(steps: ConstructorParameters<typeof MockTransport>[0], retry: any = false) {
  const t = new MockTransport(steps);
  return { t, c: new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual', retry }) };
}

describe('error mapping (mock)', () => {
  const generic: Array<[number, string, new (...a: any[]) => KaiwenError]> = [
    [400, 'INVALID_ARGUMENT', InvalidArgumentError],
    [401, 'UNAUTHENTICATED', UnauthenticatedError],
    [403, 'FORBIDDEN', ForbiddenError],
    [404, 'NOT_FOUND', NotFoundError],
    [409, 'CONFLICT', ConflictError],
    [409, 'ALREADY_EXISTS', AlreadyExistsError],
    [422, 'IDEMPOTENCY_MISMATCH', IdempotencyMismatchError],
    [413, 'PAYLOAD_TOO_LARGE', PayloadTooLargeError],
    [503, 'QUEUE_FULL', QueueFullError],
    [429, 'RATE_LIMITED', RateLimitedError],
    [504, 'TIMEOUT', ServerTimeoutError],
    [500, 'INTERNAL', InternalServerError],
  ];
  it.each(generic)('%i %s maps to its class on a read', async (status, code, Cls) => {
    const { c: client } = c([apiError(status, code, { field: 'f', items: ['a', 'b'] })]);
    const err = await client.memories.get('ws', 'm').then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(Cls);
    expect(err).toBeInstanceOf(KaiwenError);
    expect(err).toMatchObject({ code, status, field: 'f', items: ['a', 'b'] });
    expect(err.known).toBe(true);
  });

  it('carries expected and current revision on CONFLICT', async () => {
    const { c: client } = c([apiError(409, 'CONFLICT', { expected_revision: 1, current_revision: 5 })]);
    const err = await client.memories.update('ws', 'm', 1, { title: 'x' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(ConflictError);
    expect(err.expectedRevision).toBe(1);
    expect(err.currentRevision).toBe(5);
  });

  it('keeps unknown codes verbatim as a plain KaiwenError and never retries them', async () => {
    const { c: client, t } = c([apiError(503, 'SOME_FUTURE_CODE', { items: ['x'] })], { maxAttempts: 4, ...noSleep });
    const err = await client.memories.get('ws', 'm').then(() => undefined, (e) => e);
    expect(err.constructor).toBe(KaiwenError);
    expect(err).toMatchObject({ code: 'SOME_FUTURE_CODE', status: 503, known: false, catalogue: undefined, items: ['x'] });
    expect(t.requests).toHaveLength(1);
  });

  it('keeps known domain codes verbatim with items', async () => {
    const { c: client } = c([apiError(403, 'CONSENT_NOT_CURRENT')]);
    const err = await client.memories.create('ws', { title: 'x' }).then(() => undefined, (e) => e);
    expect(err.constructor).toBe(KaiwenError);
    expect(err).toMatchObject({ code: 'CONSENT_NOT_CURRENT', status: 403, known: true });
    expect(err.catalogue).toMatchObject({ retry: 'after_change' });
    const { c: c2 } = c([apiError(409, 'REVERT_CONFLICT', { items: ['mem_1'] })]);
    const e2 = await c2.memories.revert('ws', 'm', 2, 1).then(() => undefined, (e) => e);
    expect(e2.items).toEqual(['mem_1']);
  });

  it('every catalogue error code builds an error with its code and status', async () => {
    for (const [code, info] of Object.entries(ERROR_CODES)) {
      const { c: client } = c([apiError(info.status, code)]);
      const err = await client.memories.get('ws', 'm').then(() => undefined, (e) => e);
      // reads: TIMEOUT / INTERNAL are plain errors; nothing is an UnknownOutcome
      expect(err).toBeInstanceOf(KaiwenError);
      expect(err).toMatchObject({ code, status: info.status });
    }
  });

  it('a daemon that is not there is DaemonUnavailableError, never NotFoundError', async () => {
    const { c: client } = c([fail('connect_failed')]);
    const err = await client.memories.get('ws', 'm').then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(DaemonUnavailableError);
    expect(err).not.toBeInstanceOf(NotFoundError);
    expect(err).not.toBeInstanceOf(KaiwenError);
  });

  it('read failures after sending are plain transport errors, not unknown outcomes', async () => {
    expect(await c([fail('timeout')]).c.me().then(() => 0, (e) => e)).toBeInstanceOf(RequestTimeoutError);
    expect(await c([fail('connection_lost')]).c.me().then(() => 0, (e) => e)).toBeInstanceOf(ConnectionLostError);
    expect(await c([{ status: 200, headers: {}, body: '<html>' }]).c.me().then(() => 0, (e) => e)).toBeInstanceOf(ProtocolError);
    expect(await c([{ status: 502, headers: {}, body: 'bad gateway' }]).c.me().then(() => 0, (e) => e)).toBeInstanceOf(ProtocolError);
  });

  describe('writes: unknown outcome', () => {
    const write = (client: KaiwenMemory) => client.memories.create('ws', { title: 'x' });
    it.each([
      ['timeout', fail('timeout'), 'timeout'],
      ['connection reset after send', fail('connection_lost'), 'connection_lost'],
      ['oversized response', fail('response_too_large'), 'malformed_response'],
      ['non-JSON success body', { status: 201, headers: {}, body: 'oops' }, 'malformed_response'],
      ['error status without error body', { status: 500, headers: {}, body: '' }, 'malformed_response'],
      ['TIMEOUT 504', apiError(504, 'TIMEOUT'), 'server_timeout'],
      ['INTERNAL 500', apiError(500, 'INTERNAL'), 'server_internal'],
    ] as const)('%s', async (_n, step, reason) => {
      const { c: client } = c([step as never]);
      const err = await write(client).then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(UnknownOutcomeError);
      expect(err.reason).toBe(reason);
      expect(err.resolvableByRepeat).toBe(true);
      expect(err.idempotencyKey).toMatch(/^kwsdk-/);
    });

    it('a connection that never opened is certain: DaemonUnavailable, not unknown', async () => {
      const err = await write(c([fail('connect_failed')]).c).then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(DaemonUnavailableError);
    });

    it('unknown outcome of a write without idempotency slice says so (checkpoint create)', async () => {
      const { c: client } = c([fail('timeout')]);
      const err = await client.checkpoints.create('ws', { session_id: 's', task: 't' }).then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(UnknownOutcomeError);
      expect(err.resolvableByRepeat).toBe(false);
      expect(err.idempotencyKey).toBeUndefined();
    });

    it('definite refusals on a write stay ordinary errors', async () => {
      const err = await write(c([apiError(403, 'FORBIDDEN')]).c).then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(ForbiddenError);
    });
  });

});

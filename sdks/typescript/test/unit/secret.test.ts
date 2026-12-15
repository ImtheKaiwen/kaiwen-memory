import { inspect } from 'node:util';
import { describe, expect, it } from 'vitest';
import { KaiwenMemory, Secret, UnknownOutcomeError } from '../../src/index.js';
import { apiError, fail, MockTransport, noSleep } from '../helpers/mock-transport.js';

const TOKEN = 'kwn_SUPERSECRET0123456789abcdef';

function client(steps: ConstructorParameters<typeof MockTransport>[0]) {
  const t = new MockTransport(steps);
  return { t, c: new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: TOKEN, transport: t, compatibility: 'manual', retry: noSleep }) };
}

describe('credential redaction (unit)', () => {
  it('never appears in toString, JSON, inspect, template strings or own properties of the client', () => {
    const { c } = client([apiError(404, 'NOT_FOUND')]);
    const shown = [String(c), `${c}`, JSON.stringify(c), inspect(c, { depth: 10, showHidden: true }), JSON.stringify(Object.getOwnPropertyNames(c))];
    for (const s of shown) expect(s).not.toContain('SUPERSECRET');
    expect(inspect(c)).toContain('[REDACTED]');
    for (const key of Object.keys(c)) expect(JSON.stringify((c as any)[key])).not.toContain('SUPERSECRET');
  });

  it('Secret masks every conversion', () => {
    const s = new Secret(TOKEN);
    expect(`${s}`).toBe('[REDACTED]');
    expect(JSON.stringify({ s })).toBe('{"s":"[REDACTED]"}');
    expect(inspect(s, { showHidden: true })).not.toContain('SUPERSECRET');
    expect(s.reveal()).toBe(TOKEN);
  });

  it('never appears in API errors, transport errors or unknown-outcome errors', async () => {
    const cases: Array<ConstructorParameters<typeof MockTransport>[0]> = [
      [apiError(403, 'FORBIDDEN')],
      [fail('connect_failed')],
      [fail('connection_lost')],
      [{ status: 200, headers: {}, body: 'not json' }],
    ];
    for (const steps of cases) {
      const { c } = client(steps);
      for (const call of [() => c.me(), () => c.workspaces.create({ name: 'x' })]) {
        const err = await call().then(() => undefined, (e) => e);
        expect(err).toBeInstanceOf(Error);
        const dump = `${err.message} ${err.stack} ${inspect(err, { depth: 10 })} ${JSON.stringify(err)}`;
        expect(dump).not.toContain('SUPERSECRET');
      }
    }
  });

  it('the token reaches the transport only as the Authorization header, never in the URL', async () => {
    const { c, t } = client([{ status: 200, headers: {}, body: '{"id":"pr_1","name":"o","kind":"user","is_admin":true}' }]);
    await c.me();
    expect(t.requests[0]!.headers['authorization']).toBe(`Bearer ${TOKEN}`);
    expect(t.requests[0]!.url).not.toContain('SUPERSECRET');
  });

  it('health is sent without the credential', async () => {
    const { c, t } = client([{ status: 200, headers: {}, body: '{"status":"ok","version":"0.1.0","api_version":"v1","schema_version":20}' }]);
    await c.health();
    expect(t.requests[0]!.headers['authorization']).toBeUndefined();
  });

  it('rejects malformed tokens without echoing them, including from a provider', async () => {
    expect(() => new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'bad token\r\nX: y' })).toThrow(/valid bearer token/);
    try {
      new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'bad token\r\nSECRETX' });
    } catch (e) {
      expect(String(e)).not.toContain('SECRETX');
    }
    const t = new MockTransport([apiError(404, 'NOT_FOUND')]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', tokenProvider: () => 'has space', transport: t, compatibility: 'manual' });
    await expect(c.me()).rejects.toThrow(/valid bearer token/);
    expect(t.requests).toHaveLength(0);
  });

  it('a provider is called per request (rotation)', async () => {
    let n = 0;
    const t = new MockTransport([{ status: 200, headers: {}, body: '{"id":"a","name":"o","kind":"user","is_admin":true}' }]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', tokenProvider: () => `kwn_t${++n}`, transport: t, compatibility: 'manual' });
    await c.me();
    await c.me();
    expect(t.requests.map((r) => r.headers['authorization'])).toEqual(['Bearer kwn_t1', 'Bearer kwn_t2']);
  });

  it('refuses a call that needs a credential when none is configured, before sending', async () => {
    const t = new MockTransport([apiError(401, 'UNAUTHENTICATED')]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', transport: t, compatibility: 'manual' });
    await expect(c.me()).rejects.toThrow(/needs a credential/);
    expect(t.requests).toHaveLength(0);
  });

  it('keeps unused import honest', () => {
    expect(UnknownOutcomeError).toBeTypeOf('function');
  });
});

// REAL Node transport (global fetch) against a fake loopback HTTP peer: no daemon, no mock transport.
import { createServer as createHttp, type IncomingHttpHeaders, type Server } from 'node:http';
import { createServer as createNet } from 'node:net';
import type { AddressInfo } from 'node:net';
import { afterEach, describe, expect, it } from 'vitest';
import {
  ConnectionLostError,
  DaemonUnavailableError,
  KaiwenMemory,
  ProtocolError,
  RequestTimeoutError,
  UnknownOutcomeError,
} from '../../src/index.js';

const servers: Array<Server | ReturnType<typeof createNet>> = [];
const sockets = new Set<{ destroy(): void }>();
afterEach(async () => {
  for (const k of sockets) k.destroy();
  sockets.clear();
  for (const s of servers.splice(0)) await new Promise<void>((r) => (s as Server).close(() => r()));
});
const hangServer = () => createNet((k) => void sockets.add(k));
const portOf = (s: { address(): unknown }) => (s.address() as AddressInfo).port;

async function http(handler: Parameters<typeof createHttp>[1]): Promise<{ url: string; seen: IncomingHttpHeaders[]; count: () => number }> {
  const seen: IncomingHttpHeaders[] = [];
  const s = createHttp((req, res) => {
    seen.push(req.headers);
    (handler as any)(req, res);
  });
  servers.push(s);
  await new Promise<void>((r) => s.listen(0, '127.0.0.1', r));
  return { url: `http://127.0.0.1:${portOf(s)}`, seen, count: () => seen.length };
}
const client = (baseUrl: string, extra: Record<string, unknown> = {}) =>
  new KaiwenMemory({ baseUrl, token: 'kwn_realtransport', compatibility: 'manual', retry: false, ...extra });

describe('NodeFetchTransport against a fake peer (real transport)', () => {
  it('sends the bearer credential, JSON content type, and never an Origin header', async () => {
    const p = await http((_q, res) => res.end('{"id":"p","name":"n","kind":"user","is_admin":false}'));
    await client(p.url).me();
    expect(p.seen[0]!['authorization']).toBe('Bearer kwn_realtransport');
    expect(p.seen[0]!['origin']).toBeUndefined();
    expect(p.seen[0]!['user-agent']).toMatch(/^@kaiwen-technologies\/memory\//);
    const w = await http((_q, res) => { res.statusCode = 201; res.end('{"memory":{"id":"m"},"replayed":false}'); });
    await client(w.url).memories.create('ws', { title: 't' });
    expect(w.seen[0]!['content-type']).toBe('application/json');
    expect(w.seen[0]!['idempotency-key']).toMatch(/^kwsdk-/);
  });

  it('connection refused is DaemonUnavailableError', async () => {
    const s = createNet();
    await new Promise<void>((r) => s.listen(0, '127.0.0.1', r));
    const port = portOf(s);
    await new Promise<void>((r) => s.close(() => r()));
    await expect(client(`http://127.0.0.1:${port}`).me()).rejects.toBeInstanceOf(DaemonUnavailableError);
    await expect(client(`http://127.0.0.1:${port}`).memories.create('ws', { title: 't' })).rejects.toBeInstanceOf(DaemonUnavailableError);
  });

  it('a peer that never answers: read -> RequestTimeoutError, write -> UnknownOutcomeError(timeout)', async () => {
    const hang = hangServer();
    servers.push(hang);
    await new Promise<void>((r) => hang.listen(0, '127.0.0.1', r));
    const url = `http://127.0.0.1:${portOf(hang)}`;
    await expect(client(url, { timeoutMs: 150 }).me()).rejects.toBeInstanceOf(RequestTimeoutError);
    const err = await client(url, { timeoutMs: 150 }).memories.create('ws', { title: 't' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('timeout');
  });

  it('a reset after the request was received: read -> ConnectionLostError, write -> UnknownOutcomeError(connection_lost)', async () => {
    const p = await http((q) => q.socket.destroy());
    await expect(client(p.url).me()).rejects.toBeInstanceOf(ConnectionLostError);
    const err = await client(p.url).memories.create('ws', { title: 't' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('connection_lost');
    expect(p.count()).toBe(2); // retry: false in this client
  });

  it('with retries enabled a reset write is repeated with the SAME key, then reported as unknown', async () => {
    const p = await http((q) => q.socket.destroy());
    const c = new KaiwenMemory({ baseUrl: p.url, token: 'kwn_realtransport', compatibility: 'manual', retry: { maxAttempts: 3, baseDelayMs: 1, maxDelayMs: 2 } });
    const err = await c.memories.create('ws', { title: 't' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(p.seen.map((h) => h['idempotency-key'])).toHaveLength(3);
    expect(new Set(p.seen.map((h) => h['idempotency-key'])).size).toBe(1);
  });

  it('refuses redirects and never forwards the credential to the target', async () => {
    const target = await http((_q, res) => res.end('{}'));
    const p = await http((_q, res) => { res.statusCode = 307; res.setHeader('location', `${target.url}/v1/me`); res.end(); });
    await expect(client(p.url).me()).rejects.toBeInstanceOf(ConnectionLostError);
    expect(target.count()).toBe(0);
  });

  it('an oversized response is refused; a non-JSON answer is a ProtocolError', async () => {
    const p = await http((_q, res) => res.end('x'.repeat(5000)));
    const err = await client(p.url, { maxResponseBytes: 1000 }).me().then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(ProtocolError);
    const q = await http((_q, res) => res.end('<html>nope</html>'));
    await expect(client(q.url).me()).rejects.toBeInstanceOf(ProtocolError);
  });

  it('a real AbortSignal in flight is honoured by the transport', async () => {
    const hang = hangServer();
    servers.push(hang);
    await new Promise<void>((r) => hang.listen(0, '127.0.0.1', r));
    const ac = new AbortController();
    const c = client(`http://127.0.0.1:${portOf(hang)}`);
    const p = c.memories.create('ws', { title: 't' }, { signal: ac.signal }).then(() => undefined, (e) => e);
    setTimeout(() => ac.abort(), 100);
    const err = await p;
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err.reason).toBe('aborted');
  });

  it('a body that stops half way is a lost response, not a success', async () => {
    const p = await http((q, res) => { res.writeHead(200, { 'content-length': '100' }); res.write('{"id"'); setTimeout(() => q.socket.destroy(), 20); });
    await expect(client(p.url).me()).rejects.toBeInstanceOf(ConnectionLostError);
  });
});

// Plain JavaScript consumer: no TypeScript anywhere. Run from the consumer project that installed the tarball.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { inspect } from 'node:util';
import { ConfigurationError, KaiwenMemory, NotFoundError, SUPPORTED_API, UnknownOutcomeError, tokenFromEnv } from '@kaiwen-technologies/memory';

const TOKEN = 'kwn_CONSUMERSMOKE0123456789';
const seen = [];
const server = createServer((req, res) => {
  seen.push({ method: req.method, url: req.url, auth: req.headers.authorization, origin: req.headers.origin, key: req.headers['idempotency-key'] });
  res.setHeader('content-type', 'application/json');
  if (req.url === '/v1/health') return res.end(JSON.stringify({ status: 'ok', version: '0.1.0', api_version: 'v1', schema_version: 20 }));
  if (req.url === '/v1/me') return res.end(JSON.stringify({ id: 'pr_synthetic', name: 'synthetic', kind: 'user', is_admin: false }));
  if (req.method === 'POST' && req.url === '/v1/workspaces/ws_1/memories') { req.socket.destroy(); return; }
  res.statusCode = 404;
  res.end(JSON.stringify({ error: { code: 'NOT_FOUND', message: 'synthetic: not found' } }));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const baseUrl = `http://127.0.0.1:${server.address().port}`;

try {
  assert.equal(SUPPORTED_API, 'v1');
  const client = new KaiwenMemory({ baseUrl, token: TOKEN, retry: { maxAttempts: 2, baseDelayMs: 1, maxDelayMs: 2 } });

  assert.equal((await client.health()).api_version, 'v1');
  assert.equal((await client.me()).id, 'pr_synthetic');
  assert.equal(seen.at(-1).auth, `Bearer ${TOKEN}`);
  assert.equal(seen.at(-1).origin, undefined);

  await assert.rejects(client.memories.get('ws_1', 'mem_none'), NotFoundError);
  await assert.rejects(client.memories.update('ws_1', 'm', undefined, { title: 'x' }), ConfigurationError); // no blind overwrite

  const lost = await client.memories.create('ws_1', { title: 'synthetic' }).then(() => null, (e) => e);
  assert.ok(lost instanceof UnknownOutcomeError);
  const posts = seen.filter((s) => s.method === 'POST');
  assert.equal(posts.length, 2);
  assert.equal(posts[0].key, posts[1].key); // same Idempotency-Key on the automatic retry

  assert.throws(() => new KaiwenMemory({ baseUrl: 'http://example.com', token: TOKEN }), ConfigurationError);
  for (const s of [String(client), JSON.stringify(client), inspect(client, { depth: 9 }), inspect(lost, { depth: 9 })]) assert.ok(!s.includes('CONSUMERSMOKE'), 'token must not leak');
  assert.throws(() => tokenFromEnv('KAIWEN_SMOKE_UNSET')(), ConfigurationError);
  console.log('consumer smoke: OK');
} finally {
  server.closeAllConnections();
  server.close();
}

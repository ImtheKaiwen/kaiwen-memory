import { describe, expect, it } from 'vitest';
import { readFileSync, readdirSync } from 'node:fs';
import { KaiwenMemory, Secret, ConfigurationError, ProtocolError, IncompatibleDaemonError } from '../../src/index.js';
import { OPERATIONS } from '../../src/generated/catalogue.js';
import { HEALTH_OK, json, MockTransport } from '../helpers/mock-transport.js';

function mk(body: unknown = {}, status = 200) {
  const t = new MockTransport([json(status, body)]);
  return { t, c: new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual', retry: false }) };
}
const last = (t: MockTransport) => {
  const r = t.requests.at(-1)!;
  return { method: r.method, path: new URL(r.url).pathname, query: new URL(r.url).search, body: r.body === undefined ? undefined : JSON.parse(r.body), headers: r.headers };
};

describe('resource namespaces map to the catalogued operations (mock)', () => {
  const W = 'ws_1';
  const cases: Array<[string, (c: KaiwenMemory) => Promise<unknown>, string, string, unknown?]> = [
    ['workspaces.list', (c) => c.workspaces.list(), 'GET', '/v1/workspaces'],
    ['workspaces.create', (c) => c.workspaces.create({ name: 'a' }), 'POST', '/v1/workspaces', { name: 'a' }],
    ['projects.list', (c) => c.projects.list(W), 'GET', `/v1/workspaces/${W}/projects`],
    ['projects.create', (c) => c.projects.create(W, { name: 'p' }), 'POST', `/v1/workspaces/${W}/projects`, { name: 'p' }],
    ['memories.get', (c) => c.memories.get(W, 'm 1'), 'GET', `/v1/workspaces/${W}/memories/m%201`],
    ['memories.create', (c) => c.memories.create(W, { title: 't' }), 'POST', `/v1/workspaces/${W}/memories`, { title: 't' }],
    ['memories.update', (c) => c.memories.update(W, 'm', 3, { title: 't' }), 'PATCH', `/v1/workspaces/${W}/memories/m`, { title: 't', expected_revision: 3 }],
    ['memories.archive', (c) => c.memories.archive(W, 'm', 3, { message: 'x' }), 'POST', `/v1/workspaces/${W}/memories/m/archive`, { message: 'x', expected_revision: 3 }],
    ['memories.revert', (c) => c.memories.revert(W, 'm', 3, 1), 'POST', `/v1/workspaces/${W}/memories/m/revert`, { to_revision: 1, expected_revision: 3 }],
    ['memories.history', (c) => c.memories.history(W, 'm', { include_content: true }), 'GET', `/v1/workspaces/${W}/memories/m/history`],
    ['search.page', (c) => c.search.page(W, { query: 'q' }), 'POST', `/v1/workspaces/${W}/search`, { query: 'q' }],
    ['evidence.add', (c) => c.evidence.add(W, 'm', { kind: 'test_result', reference: 'r' }), 'POST', `/v1/workspaces/${W}/memories/m/evidence`, { kind: 'test_result', reference: 'r' }],
    ['evidence.list', (c) => c.evidence.list(W, 'm'), 'GET', `/v1/workspaces/${W}/memories/m/evidence`],
    ['evidence.verify', (c) => c.evidence.verify(W, 'ev', { state: 'verified' }), 'POST', `/v1/workspaces/${W}/evidence/ev/verify`, { state: 'verified' }],
    ['relations.add', (c) => c.relations.add(W, { kind: 'related_to', src: 'a', dst: 'b' }), 'POST', `/v1/workspaces/${W}/relations`, { kind: 'related_to', src: 'a', dst: 'b' }],
    ['relations.list', (c) => c.relations.list(W, { memory_id: 'a' }), 'GET', `/v1/workspaces/${W}/relations`],
    ['relations.remove', (c) => c.relations.remove(W, 'r1'), 'DELETE', `/v1/workspaces/${W}/relations/r1`],
    ['commits.list', (c) => c.commits.list(W), 'GET', `/v1/workspaces/${W}/commits`],
    ['commits.show', (c) => c.commits.show(W, 'abc'), 'GET', `/v1/workspaces/${W}/commits/abc`],
    ['commits.diff', (c) => c.commits.diff(W, 'abc'), 'GET', `/v1/workspaces/${W}/commits/abc/diff`],
    ['sessions.create', (c) => c.sessions.create(W, { client_type: 'x' }), 'POST', `/v1/workspaces/${W}/sessions`, { client_type: 'x' }],
    ['sessions.list', (c) => c.sessions.list(W), 'GET', `/v1/workspaces/${W}/sessions`],
    ['sessions.get', (c) => c.sessions.get(W, 's'), 'GET', `/v1/workspaces/${W}/sessions/s`],
    ['sessions.end', (c) => c.sessions.end(W, 's', { interrupted: true }), 'POST', `/v1/workspaces/${W}/sessions/s/end`, { interrupted: true }],
    ['checkpoints.create', (c) => c.checkpoints.create(W, { session_id: 's', task: 't' }), 'POST', `/v1/workspaces/${W}/checkpoints`, { session_id: 's', task: 't' }],
    ['checkpoints.list', (c) => c.checkpoints.list(W, { session_id: 's' }), 'GET', `/v1/workspaces/${W}/checkpoints`],
    ['checkpoints.get', (c) => c.checkpoints.get(W, 'c'), 'GET', `/v1/workspaces/${W}/checkpoints/c`],
    ['context.compile', (c) => c.context.compile(W, { session_id: 's' }), 'POST', `/v1/workspaces/${W}/context`, { session_id: 's' }],
    ['context.receipt', (c) => c.context.receipt(W, 'ctx'), 'GET', `/v1/workspaces/${W}/context/ctx`],
    ['consent.list', (c) => c.consent.list(W), 'GET', `/v1/workspaces/${W}/consents`],
    ['consent.grant', (c) => c.consent.grant(W, { principal_id: 'p', client: 'c', conversation: 'ab', capture: true, read: true }), 'POST', `/v1/workspaces/${W}/consents`],
    ['consent.revoke', (c) => c.consent.revoke(W, { principal_id: 'p', client: 'c', conversation: 'ab' }), 'POST', `/v1/workspaces/${W}/consents/revoke`],
    ['operations.status', (c) => c.operations.status(W, 'op', { principal_id: 'p', client: 'c', conversation: 'ab' }), 'GET', `/v1/workspaces/${W}/operations/op`],
    ['admin.status', (c) => c.admin.status(), 'GET', '/v1/status'],
    ['admin.revokePrincipal', (c) => c.admin.revokePrincipal('p'), 'POST', '/v1/principals/p/revoke'],
    ['admin.setGrant', (c) => c.admin.setGrant(W, 'p', { read: true }), 'PUT', `/v1/workspaces/${W}/grants/p`, { read: true }],
    ['me', (c) => c.me(), 'GET', '/v1/me'],
  ];
  it.each(cases)('%s', async (_name, call, method, path, body) => {
    const { c, t } = mk({ items: [] });
    await call(c);
    const r = last(t);
    expect(r.method).toBe(method);
    expect(r.path).toBe(path);
    if (body !== undefined) expect(r.body).toEqual(body);
    // the method/path pair is exactly one catalogued operation
    expect(Object.values(OPERATIONS).some((o) => o.method === method && o.path.replace(/\{[a-z_]+\}/g, '[^/]+') && new RegExp('^' + o.path.replace(/\{[a-z_]+\}/g, '[^/]+') + '$').test(decodeURIComponent(path)))).toBe(true);
  });

  it('only writes with an idempotency slice carry Idempotency-Key', async () => {
    for (const [name, call, , ] of cases) {
      const { c, t } = mk({ items: [], memory: {} });
      await call(c);
      const hasKey = last(t).headers['Idempotency-Key'] !== undefined;
      const expected = ['memories.create', 'memories.update', 'memories.archive', 'memories.revert', 'evidence.add', 'evidence.verify', 'relations.add', 'relations.remove'].includes(name);
      expect(hasKey, name).toBe(expected);
    }
  });

  it('every operation the resource sources call exists in the catalogue and none is outside the approved set', () => {
    const dir = new URL('../../src/resources/', import.meta.url);
    const used = new Set<string>();
    for (const f of readdirSync(dir)) for (const m of readFileSync(new URL(f, dir), 'utf8').matchAll(/call(?:<[^(]*>)?\(\s*'([a-z_]+)'/g)) used.add(m[1]!);
    for (const id of used) expect(OPERATIONS, id).toHaveProperty(id);
    const admin = [...used].filter((id) => OPERATIONS[id as keyof typeof OPERATIONS].tag === 'admin').sort();
    expect(admin).toEqual(['create_principal', 'revoke_principal', 'set_grant', 'status'].sort());
    for (const banned of ['shutdown', 'backup', 'rotate_token', 'set_token_expiry', 'capture', 'revert_commit', 'set_sharing', 'set_binding', 'set_provider', 'set_default_sharing', 'purge_session_unconfirmed', 'resolve_event', 'decide_candidate']) {
      expect(used.has(banned), banned).toBe(false);
    }
    // 'redact' and 'purge_session' are only reachable through plan/confirm helpers
    const src = readFileSync(new URL('redactions.ts', dir), 'utf8') + readFileSync(new URL('sessions.ts', dir), 'utf8');
    expect(src).not.toMatch(/async redact\(|redact\(workspaceId/);
  });

  it('update, archive and revert refuse a missing or invalid expected revision before sending', async () => {
    const { c, t } = mk();
    for (const bad of [undefined, null, -1, 1.5, NaN, '3'] as any[]) {
      await expect(c.memories.update(W, 'm', bad, { title: 'x' })).rejects.toThrow(ConfigurationError);
      await expect(c.memories.archive(W, 'm', bad)).rejects.toThrow(ConfigurationError);
      await expect(c.memories.revert(W, 'm', bad, 1)).rejects.toThrow(ConfigurationError);
    }
    // a stray expected_revision in the changes cannot override the explicit argument
    await c.memories.update(W, 'm', 7, { title: 'x', expected_revision: 1 } as any);
    expect(last(t).body.expected_revision).toBe(7);
    expect(t.requests).toHaveLength(1);
  });

  it('requires identifiers', async () => {
    const { c, t } = mk();
    await expect(c.memories.get('', 'm')).rejects.toThrow(ConfigurationError);
    await expect(c.memories.get(W, '')).rejects.toThrow(ConfigurationError);
    expect(t.requests).toHaveLength(0);
  });

  it('path parameters are encoded (no path injection)', async () => {
    const { c, t } = mk();
    await c.memories.get(W, '../admin/shutdown');
    expect(new URL(t.requests[0]!.url).pathname).toBe(`/v1/workspaces/${W}/memories/..%2Fadmin%2Fshutdown`);
  });

  it('sends the Kaiwen-Operation header as JSON text', async () => {
    const { c, t } = mk({ memory: {} });
    const op = { id: '00000000000000000000000000000001', tool: 'memory_remember', client: 'claude-code', conversation: 'ab' };
    await c.memories.create(W, { title: 'x' }, { operation: op });
    expect(JSON.parse(t.requests[0]!.headers['Kaiwen-Operation']!)).toEqual(op);
  });

  it('admin.createPrincipal hides the new token inside a Secret', async () => {
    const { c } = mk({ principal: { id: 'p', name: 'n', kind: 'user', is_admin: false }, token: 'kwn_NEWTOKEN' }, 201);
    const r = await c.admin.createPrincipal({ name: 'n', kind: 'user' });
    expect(r.token).toBeInstanceOf(Secret);
    expect(JSON.stringify(r)).not.toContain('NEWTOKEN');
    expect(r.token.reveal()).toBe('kwn_NEWTOKEN');
    const bad = mk({ principal: {}, token: '' }, 201);
    await expect(bad.c.admin.createPrincipal({ name: 'n', kind: 'user' })).rejects.toBeInstanceOf(ProtocolError);
  });
});

describe('plan then confirm (mock)', () => {
  const plan = { dry_run: true, token: 'tok_1', memories: ['m'] };
  it('redactions: plan changes nothing and confirm replays the same targets with the token', async () => {
    const t = new MockTransport([json(200, plan), json(200, { dry_run: false, memories: ['m'] })]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual' });
    const p = await c.redactions.plan('ws', { memory_ids: ['m'] });
    expect(JSON.parse(t.requests[0]!.body!)).toEqual({ memory_ids: ['m'], dry_run: true });
    expect(p.token).toBe('tok_1');
    await c.redactions.confirm('ws', p);
    expect(JSON.parse(t.requests[1]!.body!)).toEqual({ memory_ids: ['m'], confirm: 'tok_1' });
    expect(t.requests[1]!.headers['Idempotency-Key']).toBeUndefined();
  });
  it('a plan answer without a token is refused', async () => {
    const t = new MockTransport([json(200, { dry_run: true })]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual' });
    await expect(c.redactions.plan('ws', { memory_ids: ['m'] })).rejects.toBeInstanceOf(ProtocolError);
  });
  it('session purge is two-step too', async () => {
    const t = new MockTransport([json(200, { dry_run: true, token: 'tok_s' }), json(200, { dry_run: false })]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual' });
    const p = await c.sessions.planPurge('ws', 's1', { conversations: ['ab'] });
    await c.sessions.confirmPurge('ws', p);
    expect(JSON.parse(t.requests[0]!.body!)).toEqual({ conversations: ['ab'], dry_run: true });
    expect(JSON.parse(t.requests[1]!.body!)).toEqual({ conversations: ['ab'], confirm: 'tok_s' });
    expect(t.requests[1]!.url).toContain('/sessions/s1/purge');
  });
});

describe('compatibility (mock)', () => {
  it('health accepts api_version v1 and refuses anything else', async () => {
    const ok = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', transport: new MockTransport([HEALTH_OK]) });
    expect(await ok.health()).toMatchObject({ api_version: 'v1' });
    const v2 = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', transport: new MockTransport([json(200, { status: 'ok', version: '9', api_version: 'v2', schema_version: 1 })]) });
    await expect(v2.health()).rejects.toBeInstanceOf(IncompatibleDaemonError);
  });
  it('lazy mode checks health once before the first other call, and only once', async () => {
    const t = new MockTransport([HEALTH_OK, json(200, { id: 'p' }), json(200, { id: 'p' })]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t });
    await c.me();
    await c.me();
    expect(t.requests.map((r) => new URL(r.url).pathname)).toEqual(['/v1/health', '/v1/me', '/v1/me']);
  });
  it('lazy mode refuses an incompatible daemon before sending the credential anywhere else, and re-checks after a failed check', async () => {
    const t = new MockTransport([json(200, { status: 'ok', version: '9', api_version: 'v2', schema_version: 1 })]);
    const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t });
    await expect(c.me()).rejects.toBeInstanceOf(IncompatibleDaemonError);
    await expect(c.me()).rejects.toBeInstanceOf(IncompatibleDaemonError);
    expect(t.requests.every((r) => new URL(r.url).pathname === '/v1/health')).toBe(true);
    expect(t.requests.every((r) => r.headers['authorization'] === undefined)).toBe(true);
  });
});

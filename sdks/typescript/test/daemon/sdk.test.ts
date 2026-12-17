import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  ConflictError,
  DaemonUnavailableError,
  ForbiddenError,
  IdempotencyMismatchError,
  InvalidArgumentError,
  KaiwenError,
  KaiwenMemory,
  NotFoundError,
  UnauthenticatedError,
  UnknownOutcomeError,
  RequestAbortedError,
  tokenFromFile,
  type Memory,
} from '../../src/index.js';
import { HttpCore, matchOperation } from '../../src/core.js';
import { startDaemon, type Daemon } from '../helpers/daemon.js';
import { DropTransport } from '../helpers/drop-transport.js';

let d: Daemon;
let owner: KaiwenMemory;
beforeAll(async () => {
  d = await startDaemon();
  owner = d.owner();
});
afterAll(() => d?.dispose());

let n = 0;
const uniq = (p: string) => `${p}-${process.pid}-${++n}`;
async function workspace(): Promise<string> {
  return (await owner.workspaces.create({ name: uniq('ws') })).id;
}
async function principal(kind: 'user' | 'agent', grants: { read?: boolean; write?: boolean; verify?: boolean; admin?: boolean } | undefined, ws?: string, isAdmin = false) {
  const p = await owner.admin.createPrincipal({ name: uniq(kind), kind, ...(isAdmin ? { is_admin: true } : {}) });
  if (ws && grants) await owner.admin.setGrant(ws, p.principal.id, grants);
  return { id: p.principal.id, client: d.client(p.token.reveal()), token: p.token };
}
/** Raw admin call for surfaces the SDK deliberately does not expose (sharing firewall setup). */
async function rawOwner(method: string, path: string, body?: unknown): Promise<unknown> {
  const core = new HttpCore({ baseUrl: d.baseUrl, token: d.ownerToken, compatibility: 'manual', retry: false });
  return (await core.execute({ operationId: matchOperation(method, path), method, pathAndQuery: path, headers: {}, ...(body !== undefined ? { body: JSON.stringify(body) } : {}), anonymousOk: false, anonymous: false })).body;
}
async function shareWith(ws: string, agentId: string): Promise<void> {
  await rawOwner('PUT', `/v1/workspaces/${ws}/sharing/providers`, { name: 'external', level: 'external' });
  await rawOwner('PUT', `/v1/workspaces/${ws}/sharing/bindings`, { principal_id: agentId, destination: 'external' });
  await rawOwner('PUT', `/v1/workspaces/${ws}/sharing/defaults`, { principal_id: agentId, privacy: 'shareable' });
}
async function eventually<T>(fn: () => Promise<T>, ok: (v: T) => boolean): Promise<T> {
  let v = await fn();
  for (let i = 0; i < 50 && !ok(v); i++) {
    await new Promise((r) => setTimeout(r, 100));
    v = await fn();
  }
  return v;
}

describe('SDK against a real daemon', () => {
  it('health reports api v1 and the credential file provider works', async () => {
    const h = await d.client(undefined).health();
    expect(h).toMatchObject({ status: 'ok', api_version: 'v1' });
    expect(typeof h.schema_version).toBe('number');
    const viaFile = d.client(undefined, { tokenProvider: tokenFromFile(d.tokenFile) });
    expect((await viaFile.me()).is_admin).toBe(true);
  });

  it('workspace, project and memory lifecycle: create, get, update, history, archive, revert', async () => {
    const ws = await workspace();
    const proj = await owner.projects.create(ws, { name: 'alpha-project' });
    expect((await owner.projects.list(ws)).map((p) => p.id)).toContain(proj.id);
    const created = await owner.memories.create(ws, { title: 'Synthetic fact', content: 'The synthetic sky is teal.', project_id: proj.id });
    expect(created.replayed).toBe(false);
    const m = created.memory;
    expect(m.revision).toBe(1);
    const upd = await owner.memories.update(ws, m.id, 1, { content: 'The synthetic sky is violet.' });
    expect(upd.memory.revision).toBe(2);
    const hist = await owner.memories.history(ws, m.id, { include_content: true });
    expect(JSON.stringify(hist)).toContain('teal');
    const rev = await owner.memories.revert(ws, m.id, 2, 1);
    expect(rev.memory.revision).toBe(3);
    expect((await owner.memories.get(ws, m.id)).content).toBe('The synthetic sky is teal.');
    const arch = await owner.memories.archive(ws, m.id, 3, { message: 'done' });
    expect(arch.memory.status).not.toBe('active');
    const commits = await owner.commits.list(ws, { memory_id: m.id });
    expect(commits.items.length).toBeGreaterThanOrEqual(4);
    const first = commits.items[0]!;
    expect((await owner.commits.show(ws, first.commit.commit_id)).commit.commit_id).toBe(first.commit.commit_id);
    expect((await owner.commits.diff(ws, first.commit.commit_id)).commit.commit.commit_id).toBe(first.commit.commit_id);
  });

  it('revision conflict: ConflictError carries both revisions and nothing is overwritten', async () => {
    const ws = await workspace();
    const { memory } = await owner.memories.create(ws, { title: 'c', content: 'v1' });
    await owner.memories.update(ws, memory.id, 1, { content: 'v2' });
    const err = await owner.memories.update(ws, memory.id, 1, { content: 'stale' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(ConflictError);
    expect(err).toMatchObject({ code: 'CONFLICT', status: 409, expectedRevision: 1, currentRevision: 2 });
    expect((await owner.memories.get(ws, memory.id)).content).toBe('v2');
    // the SDK does not fetch-and-retry: exactly one revision was added
    expect((await owner.memories.get(ws, memory.id)).revision).toBe(2);
    // the daemon also refuses a request with no revision at all (bypassing the SDK guard)
    const e2 = await rawOwner('PATCH', `/v1/workspaces/${ws}/memories/${memory.id}`, { title: 'x' }).then(() => undefined, (e) => e);
    expect(e2).toBeInstanceOf(InvalidArgumentError);
  });

  it('idempotent replay returns the first outcome; a different body with the same key is IdempotencyMismatchError', async () => {
    const ws = await workspace();
    const body = { title: 'once', content: 'once content' };
    const a = await owner.memories.create(ws, body, { idempotencyKey: 'sdk-k1' });
    const b = await owner.memories.create(ws, body, { idempotencyKey: 'sdk-k1' });
    expect(a.replayed).toBe(false);
    expect(b).toMatchObject({ replayed: true });
    expect(b.memory.id).toBe(a.memory.id);
    await expect(owner.memories.create(ws, { title: 'other', content: 'x' }, { idempotencyKey: 'sdk-k1' })).rejects.toBeInstanceOf(IdempotencyMismatchError);
    expect((await owner.memories.list(ws)).items).toHaveLength(1);
  });

  it('a dropped write is an unknown outcome resolved by repeating it with the same key', async () => {
    const ws = await workspace();
    const dropper = d.owner({ transport: new DropTransport(), compatibility: 'manual' });
    const body = { title: 'lost', content: 'lost response' };
    const err = await dropper.memories.create(ws, body, { idempotencyKey: 'sdk-lost-1' }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(UnknownOutcomeError);
    expect(err).toMatchObject({ reason: 'aborted', idempotencyKey: 'sdk-lost-1', resolvableByRepeat: true });
    // cancellation is not rollback: the write is applied
    const page = await eventually(() => owner.memories.list(ws), (p) => p.items.length === 1);
    expect(page.items).toHaveLength(1);
    const again = await owner.memories.create(ws, body, { idempotencyKey: 'sdk-lost-1' });
    expect(again.replayed).toBe(true);
    expect(again.memory.id).toBe(page.items[0]!.id);
    expect((await owner.memories.list(ws)).items).toHaveLength(1);
  });

  it('an already-aborted signal sends nothing', async () => {
    const ws = await workspace();
    const ac = new AbortController();
    ac.abort();
    await expect(owner.memories.create(ws, { title: 'never sent' }, { signal: ac.signal })).rejects.toBeInstanceOf(RequestAbortedError);
    expect((await owner.memories.list(ws)).items).toHaveLength(0);
  });

  it('pagination iterator follows next_cursor and honours maxItems; search iterates too', async () => {
    const ws = await workspace();
    for (let i = 1; i <= 5; i++) await owner.memories.create(ws, { title: `page item ${i}`, content: `pagetoken content ${i}` });
    const all: Memory[] = [];
    for await (const m of owner.memories.iterate(ws, { limit: 2 }, { maxItems: 100 })) all.push(m);
    expect(all).toHaveLength(5);
    expect(new Set(all.map((m) => m.id)).size).toBe(5);
    const some: Memory[] = [];
    for await (const m of owner.memories.iterate(ws, { limit: 2 }, { maxItems: 3 })) some.push(m);
    expect(some).toHaveLength(3);
    const hits = [];
    for await (const h of owner.search.iterate(ws, { query: 'pagetoken', limit: 2 }, { maxItems: 10 })) hits.push(h);
    expect(hits).toHaveLength(5);
    await expect(owner.memories.list(ws, { limit: 0 })).rejects.toBeInstanceOf(InvalidArgumentError);
    await expect(owner.memories.list(ws, { limit: 201 })).rejects.toBeInstanceOf(InvalidArgumentError);
  });

  it('redaction is plan then confirm: the plan changes nothing, confirm erases, a repeat is harmless', async () => {
    const ws = await workspace();
    const { memory } = await owner.memories.create(ws, { title: 'to erase', content: 'sdkredactmarker' });
    expect((await owner.search.page(ws, { query: 'sdkredactmarker' })).items).toHaveLength(1);
    const plan = await owner.redactions.plan(ws, { memory_ids: [memory.id] });
    expect(plan.token).toBeTruthy();
    expect((await owner.memories.get(ws, memory.id)).content).toBe('sdkredactmarker'); // nothing changed yet
    const done = await owner.redactions.confirm(ws, plan);
    expect(done.dry_run).toBe(false);
    await owner.redactions.confirm(ws, plan); // harmless
    expect((await owner.memories.get(ws, memory.id)).content).toBe('[redacted]');
    expect(JSON.stringify(await owner.memories.history(ws, memory.id, { include_content: true }))).not.toContain('sdkredactmarker');
    expect((await owner.search.page(ws, { query: 'sdkredactmarker' })).items).toHaveLength(0);
  });

  it('a forged redaction token is refused and erases nothing', async () => {
    const ws = await workspace();
    const { memory } = await owner.memories.create(ws, { title: 'keep', content: 'keepmarker' });
    const err = await owner.redactions.confirm(ws, { targets: { memory_ids: [memory.id] }, token: 'forged', preview: {} as never }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(KaiwenError);
    expect((await owner.memories.get(ws, memory.id)).content).toBe('keepmarker');
  });

  it('sessions, checkpoints and context compile work end to end', async () => {
    const ws = await workspace();
    await owner.memories.create(ws, { title: 'Context fact', content: 'ctxmarker is relevant', pinned: true });
    const s = await owner.sessions.create(ws, { client_type: 'sdk-test' });
    expect((await owner.sessions.get(ws, s.id)).id).toBe(s.id);
    const cp = await owner.checkpoints.create(ws, { session_id: s.id, task: 'write the synthetic report', next_action: 'review' });
    expect((await owner.checkpoints.get(ws, cp.checkpoint.id)).checkpoint.id).toBe(cp.checkpoint.id);
    expect((await owner.checkpoints.list(ws, { session_id: s.id })).length).toBeGreaterThanOrEqual(1);
    const ctx = await owner.context.compile(ws, { session_id: s.id, query: 'ctxmarker' });
    expect(ctx.text).toContain('ctxmarker');
    expect((await owner.context.receipt(ws, ctx.context_id)).context_id).toBe(ctx.context_id);
    expect((await owner.sessions.end(ws, s.id)).id).toBe(s.id);
    // session purge is two steps as well
    const plan = await owner.sessions.planPurge(ws, s.id);
    expect(plan.token).toBeTruthy();
    expect((await owner.sessions.get(ws, s.id)).id).toBe(s.id);
    await owner.sessions.confirmPurge(ws, plan);
  });

  it('evidence and relations round trip', async () => {
    const ws = await workspace();
    const a = (await owner.memories.create(ws, { title: 'a', content: 'ea' })).memory;
    const b = (await owner.memories.create(ws, { title: 'b', content: 'eb' })).memory;
    const ev = await owner.evidence.add(ws, a.id, { kind: 'external_source', reference: 'https://example.invalid/synthetic' });
    expect((await owner.evidence.list(ws, a.id)).items.length).toBeGreaterThanOrEqual(1);
    const rel = await owner.relations.add(ws, { kind: 'related_to', src: a.id, dst: b.id });
    expect((await owner.relations.list(ws, { memory_id: a.id })).items).toHaveLength(1);
    await owner.relations.remove(ws, (rel as any).relation.id);
    expect((await owner.relations.list(ws, { memory_id: a.id })).items).toHaveLength(0);
    expect(ev).toBeTruthy();
  });

  describe('negative authorization with synthetic principals', () => {
    it('a read-only user cannot create, update or archive a memory but can read', async () => {
      const ws = await workspace();
      const { memory } = await owner.memories.create(ws, { title: 'ro', content: 'readable' });
      const reader = await principal('user', { read: true }, ws);
      expect((await reader.client.memories.get(ws, memory.id)).content).toBe('readable');
      await expect(reader.client.memories.create(ws, { title: 'x' })).rejects.toBeInstanceOf(ForbiddenError);
      await expect(reader.client.memories.update(ws, memory.id, 1, { title: 'x' })).rejects.toBeInstanceOf(ForbiddenError);
      await expect(reader.client.memories.archive(ws, memory.id, 1)).rejects.toBeInstanceOf(ForbiddenError);
      expect((await owner.memories.list(ws)).items).toHaveLength(1);
    });

    it('an agent cannot verify evidence, even with the verify grant', async () => {
      const ws = await workspace();
      const agent = await principal('agent', { read: true, write: true, verify: true }, ws);
      await shareWith(ws, agent.id);
      const { memory } = await agent.client.memories.create(ws, { title: 'agent note', content: 'by an agent' });
      const ev = await agent.client.evidence.add(ws, memory.id, { kind: 'external_source', reference: 'https://example.invalid/e' });
      const evidenceId = ((ev as any).evidence?.id ?? (ev as any).id) as string;
      expect(evidenceId).toBeTruthy();
      const err = await agent.client.evidence.verify(ws, evidenceId, { state: 'verified' }).then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(ForbiddenError);
      // and cannot plan a redaction or a session purge either
      await expect(agent.client.redactions.plan(ws, { memory_ids: [memory.id] })).rejects.toBeInstanceOf(ForbiddenError);
    });

    it('a non-admin user cannot create a workspace; an agent cannot administer principals', async () => {
      const user = await principal('user', undefined);
      await expect(user.client.workspaces.create({ name: uniq('nope') })).rejects.toBeInstanceOf(ForbiddenError);
      await expect(user.client.admin.createPrincipal({ name: 'x', kind: 'user' })).rejects.toBeInstanceOf(ForbiddenError);
      await expect(user.client.admin.status()).rejects.toBeInstanceOf(ForbiddenError);
    });

    it('another workspace is not found, not forbidden (no probing); unknown and missing credentials are 401', async () => {
      const wsA = await workspace();
      const wsB = await workspace();
      const reader = await principal('user', { read: true }, wsA);
      await expect(reader.client.memories.list(wsB)).rejects.toBeInstanceOf(NotFoundError);
      await expect(d.client('kwn_' + 'f'.repeat(48)).me()).rejects.toBeInstanceOf(UnauthenticatedError);
      const noToken = d.client(undefined);
      await expect(noToken.me()).rejects.toThrow(/needs a credential/); // refused client-side, nothing sent
      await expect(new KaiwenMemory({ baseUrl: d.baseUrl, token: 'kwn_' + 'e'.repeat(48) }).workspaces.list()).rejects.toBeInstanceOf(UnauthenticatedError);
    });
  });

  it('a revoked credential stops working at once', async () => {
    const p = await principal('user', undefined);
    expect((await p.client.me()).id).toBe(p.id);
    await owner.admin.revokePrincipal(p.id);
    await expect(p.client.me()).rejects.toBeInstanceOf(UnauthenticatedError);
  });

  it('consent: grant, list, agent write allowed, revoke, then CONSENT_NOT_CURRENT with the error object intact', async () => {
    const ws = await workspace();
    const agent = await principal('agent', { read: true, write: true }, ws);
    const conversation = '00112233445566778899aabbccddeeff';
    await shareWith(ws, agent.id);
    const session = await agent.client.sessions.create(ws, { client_type: 'claude-code', conversation });
    const consent = await owner.consent.grant(ws, { principal_id: agent.id, client: 'claude-code', conversation, capture: true, read: true });
    expect((await owner.consent.list(ws)).map((c) => c.generation)).toContain(consent.generation);
    const op = (id: string) => ({ id, tool: 'memory_remember', client: 'claude-code', conversation, session_id: session.id, generation: consent.generation });
    const ok = await agent.client.memories.create(ws, { title: 'allowed', content: 'while consent is current', origin_session_id: session.id }, { operation: op('00000000000000000000000000000001') });
    expect(ok.memory.revision).toBe(1);
    const st = await owner.operations.status(ws, '00000000000000000000000000000001', { principal_id: agent.id, client: 'claude-code', conversation });
    expect(st).toMatchObject({ recorded: true });
    expect((await owner.consent.revoke(ws, { principal_id: agent.id, client: 'claude-code', conversation })).revoked).toBe(true);
    const err = await agent.client.memories.create(ws, { title: 'refused', content: 'after revocation', origin_session_id: session.id }, { operation: op('00000000000000000000000000000002') }).then(() => undefined, (e) => e);
    expect(err).toBeInstanceOf(KaiwenError);
    expect(err).toMatchObject({ code: 'CONSENT_NOT_CURRENT', status: 403, known: true });
    expect(err.catalogue.retry).toBe('after_change');
    expect(err).not.toBeInstanceOf(UnknownOutcomeError);
    const after = await owner.memories.list(ws);
    expect(after.items).toHaveLength(1);
    expect(JSON.stringify(after)).not.toContain('after revocation');
  });

  it('browser-style requests are refused by the daemon (documented): an Origin header gets 403', async () => {
    const r = await fetch(`${d.baseUrl}/v1/health`, { headers: { origin: 'http://localhost:3000' } }).catch(() => undefined);
    // Node's fetch forbids no header names, so this reaches the daemon; the SDK never sends Origin.
    expect(r?.status).toBe(403);
  });

  it('the SDK itself sends no Origin header', async () => {
    // asserted indirectly: every call above succeeded against a daemon that rejects any Origin
    expect((await owner.health()).status).toBe('ok');
  });
});

describe('daemon stopped', () => {
  it('is DaemonUnavailableError, never an empty result or NotFound', async () => {
    const d2 = await startDaemon();
    try {
      const c = d2.owner();
      expect((await c.workspaces.list()).length).toBe(0);
      d2.stop();
      const err = await c.workspaces.list().then(() => undefined, (e) => e);
      expect(err).toBeInstanceOf(DaemonUnavailableError);
      expect(err).not.toBeInstanceOf(NotFoundError);
      await expect(c.health()).rejects.toBeInstanceOf(DaemonUnavailableError);
      // a write to a stopped daemon is certain not to have happened: DaemonUnavailable, not UnknownOutcome
      const w = await c.workspaces.create({ name: 'x' }).then(() => undefined, (e) => e);
      expect(w).toBeInstanceOf(DaemonUnavailableError);
    } finally {
      d2.dispose();
    }
  });
});

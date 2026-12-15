// Credential exposure audit and credential continuity (mock): a token must not reach messages, string/JSON/inspect forms,
// cause chains, objects reachable from an error, or anything the SDK logs.
import { describe, expect, it, vi } from 'vitest';
import { inspect } from 'node:util';
import { KaiwenMemory, CredentialContinuityError, UnknownOutcomeError, ConfigurationError, TransportFailure } from '../../src/index.js';
import { apiError, fail, json, MockTransport } from '../helpers/mock-transport.js';

const TOKEN = 'kwn_AUDIT_secret_value_0123456789';
const OTHER = 'kwn_AUDIT_other_value_9876543210';
const opts = { maxAttempts: 3, sleep: async () => undefined, random: () => 0.5 };

/** Every string reachable from `root` through own properties (also hidden ones), symbols and the cause chain. */
function reachableStrings(root: unknown): string[] {
  const seen = new Set<unknown>();
  const out: string[] = [];
  const walk = (v: unknown, depth: number) => {
    if (typeof v === 'string') return void out.push(v);
    if (v === null || typeof v !== 'object' && typeof v !== 'function') return;
    if (seen.has(v) || depth > 12) return;
    seen.add(v);
    for (const k of Reflect.ownKeys(v as object)) {
      out.push(String(k));
      let d: PropertyDescriptor | undefined;
      try { d = Object.getOwnPropertyDescriptor(v, k); } catch { continue; }
      if (d && 'value' in d) walk(d.value, depth + 1);
    }
    if (v instanceof Error) walk(v.cause, depth + 1);
  };
  walk(root, 0);
  return out;
}

function audit(e: unknown, secrets: string[]) {
  const forms: string[] = [];
  try { forms.push(String(e)); } catch { /* ignore */ }
  try { forms.push(JSON.stringify(e) ?? ''); } catch { /* ignore */ }
  forms.push(inspect(e, { depth: null, showHidden: true }));
  if (e instanceof Error) forms.push(e.message, e.stack ?? '', e.toString());
  forms.push(...reachableStrings(e));
  const all = forms.join('\n');
  for (const s of secrets) expect(all.includes(s), `a credential appears in ${all.slice(0, 200)}`).toBe(false);
}

const mk = (steps: ConstructorParameters<typeof MockTransport>[0], provider?: () => string | Promise<string>) => {
  const t = new MockTransport(steps);
  const c = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', ...(provider ? { tokenProvider: provider } : { token: TOKEN }), transport: t, compatibility: 'manual', retry: opts, timeoutMs: 50 });
  return { t, c };
};
const MEM = json(201, { memory: { id: 'm1', revision: 1 }, replayed: false });

describe('credential exposure (mock)', () => {
  it('a transport error that carries the token and request headers is sanitized in every error form', async () => {
    const leaky = Object.assign(new Error(`socket failed for Authorization: Bearer ${TOKEN}`), { request: { headers: { authorization: `Bearer ${TOKEN}` } }, code: 'ECONNRESET' });
    const bad = new TransportFailure('connection_lost', `lost ${TOKEN}`, { cause: leaky });
    for (const steps of [[bad], [bad, bad, bad], [new Error(`raw ${TOKEN}`) as never]]) {
      const { c } = mk(steps as never);
      const w = await c.memories.create('ws', { title: 'x' }).then(() => undefined, (e) => e);
      expect(w).toBeInstanceOf(UnknownOutcomeError);
      audit(w, [TOKEN]);
      const r = await c.memories.get('ws', 'm1').then(() => undefined, (e) => e);
      audit(r, [TOKEN]);
    }
  });

  it('a daemon message, field and items that echo the token or a Bearer value are scrubbed', async () => {
    const { c } = mk([apiError(400, 'INVALID_ARGUMENT', { field: `h ${TOKEN}`, items: [`Bearer ${OTHER}`, TOKEN] })]);
    const e = await c.memories.create('ws', { title: 'x' }).then(() => undefined, (x) => x);
    expect((e as Error).message).toBe('mock INVALID_ARGUMENT');
    const e2 = await mk([apiError(400, 'INVALID_ARGUMENT', { message: `echo ${TOKEN} Bearer ${OTHER}` })]).c.memories.get('ws', 'm1').then(() => undefined, (x) => x);
    expect((e2 as Error).message).toBe('echo [REDACTED] Bearer [REDACTED]');
    audit(e, [TOKEN, OTHER]);
    audit(e2, [TOKEN, OTHER]);
  });

  it('a failing token provider is not chained (its error may hold the credential)', async () => {
    const { c } = mk([MEM], () => { throw Object.assign(new Error(`cannot refresh ${OTHER}`), { token: OTHER }); });
    const e = await c.memories.get('ws', 'm1').then(() => undefined, (x) => x);
    expect(e).toBeInstanceOf(ConfigurationError);
    audit(e, [TOKEN, OTHER]);
  });

  it('credential continuity stops carry no token, in the stop, the unknown outcome or the client', async () => {
    let n = 0;
    const { c, t } = mk([fail('connection_lost'), MEM], () => (n++ === 0 ? TOKEN : OTHER));
    const e = await c.memories.create('ws', { title: 'x' }).then(() => undefined, (x) => x);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
    expect((e as Error).cause).toBeInstanceOf(CredentialContinuityError);
    expect(t.requests).toHaveLength(1); // the retry was never sent under the other credential
    audit(e, [TOKEN, OTHER]);
    audit(c, [TOKEN, OTHER]);
    audit(t.requests.length, [TOKEN]);
  });

  it('a stopped write without an unknown outcome surfaces CredentialContinuityError with the prior daemon error', async () => {
    let n = 0;
    const { c } = mk([apiError(503, 'QUEUE_FULL'), MEM], () => (n++ === 0 ? TOKEN : OTHER));
    const e = await c.memories.create('ws', { title: 'x' }).then(() => undefined, (x) => x);
    expect(e).toBeInstanceOf(CredentialContinuityError);
    expect((e as CredentialContinuityError).prior?.code).toBe('QUEUE_FULL');
    audit(e, [TOKEN, OTHER]);
  });

  it('a caller abort reason that carries the token is sanitized', async () => {
    const ac = new AbortController();
    const { c } = mk([fail('connection_lost'), MEM]);
    const t2 = new MockTransport([async () => { ac.abort(new Error(`user aborted ${TOKEN}`)); throw new TransportFailure('aborted', 'aborted', { cause: ac.signal.reason }); }]);
    const c2 = new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: TOKEN, transport: t2, compatibility: 'manual', retry: opts });
    const e = await c2.memories.create('ws', { title: 'x' }, { signal: ac.signal }).then(() => undefined, (x) => x);
    expect(e).toBeInstanceOf(UnknownOutcomeError);
    audit(e, [TOKEN]);
    void c;
  });

  it('nothing is logged by the SDK', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((m) => vi.spyOn(console, m).mockImplementation(() => undefined));
    const w = vi.spyOn(process.stderr, 'write').mockImplementation(() => true);
    const o = vi.spyOn(process.stdout, 'write').mockImplementation(() => true);
    try {
      const { c } = mk([fail('timeout'), apiError(503, 'QUEUE_FULL'), MEM]);
      await c.memories.create('ws', { title: 'x' }).catch(() => undefined);
      await c.memories.get('ws', 'm1').catch(() => undefined);
    } finally {
      for (const s of spies) expect(s).not.toHaveBeenCalled();
      expect(w).not.toHaveBeenCalled();
      expect(o).not.toHaveBeenCalled();
      [...spies, w, o].forEach((s) => s.mockRestore());
    }
  });

  it('the client object does not expose the token in any form', () => {
    const { c } = mk([MEM]);
    audit(c, [TOKEN]);
  });
});

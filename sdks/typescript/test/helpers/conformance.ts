// Runs the shared kaiwen-conformance/1 cases THROUGH the SDK's own pipeline (HttpCore: loopback policy, credential,
// catalogue-driven retry, error mapping, transport) against a real daemon. Not a separate raw fetch.
import { deepStrictEqual } from 'node:assert';
import { readdirSync, readFileSync } from 'node:fs';
import { HttpCore, matchOperation, type PreparedCall } from '../../src/core.js';
import { DaemonUnavailableError, KaiwenError, UnknownOutcomeError } from '../../src/index.js';
import { ERROR_CODES } from '../../src/generated/catalogue.js';
import type { Transport } from '../../src/transport.js';
import { DropTransport } from './drop-transport.js';
import type { Daemon } from './daemon.js';

const CASES_DIR = new URL('../../../../contracts/conformance/cases/', import.meta.url);

export interface Step {
  as?: string;
  method?: string;
  path?: string;
  headers?: Record<string, unknown>;
  body?: unknown;
  raw_body?: string;
  content_type?: string;
  expect?: Record<string, any>;
  save?: Record<string, string>;
  eventually?: boolean;
  action?: 'send_and_drop' | 'stop_daemon';
}
export interface Case {
  format: string;
  id: string;
  covers: string[];
  steps: Step[];
}

export function loadCases(): Case[] {
  return readdirSync(CASES_DIR)
    .filter((f) => f.endsWith('.json'))
    .sort()
    .map((f) => JSON.parse(readFileSync(new URL(f, CASES_DIR), 'utf8')) as Case);
}

const ALLOWED_EXPECT = new Set(['status', 'code', 'equals', 'present', 'absent', 'null', 'length', 'contains', 'not_contains', 'transport']);

function subst(v: any, vars: Map<string, unknown>): any {
  if (typeof v === 'string') {
    const m = /^\{(\w+)\}$/.exec(v);
    if (m && vars.has(m[1]!)) return vars.get(m[1]!);
    return v.replace(/\{(\w+)\}/g, (all, n: string) => (vars.has(n) ? String(vars.get(n)) : all));
  }
  if (Array.isArray(v)) return v.map((x) => subst(x, vars));
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, subst(x, vars)]));
  return v;
}

export function pointer(doc: unknown, ptr: string): { found: boolean; value?: unknown } {
  let cur: any = doc;
  if (ptr === '') return { found: true, value: cur };
  for (const raw of ptr.split('/').slice(1)) {
    const k = raw.replace(/~1/g, '/').replace(/~0/g, '~');
    if (cur === null || typeof cur !== 'object' || !(k in cur)) return { found: false };
    cur = cur[k];
  }
  return { found: true, value: cur };
}

interface Outcome {
  status?: number;
  body?: any;
  transportUnavailable?: boolean;
}

export class ConformanceRun {
  readonly vars = new Map<string, unknown>();
  readonly #cores = new Map<string, HttpCore>();
  readonly #daemon: Daemon;
  /** operations seen, to show the run really went through the catalogue-aware pipeline */
  readonly operationsSeen = new Set<string>();

  constructor(daemon: Daemon) {
    this.#daemon = daemon;
  }

  #core(as: string | undefined, transport?: Transport): HttpCore {
    const who = as ?? 'owner';
    const cacheKey = transport ? `${who}#custom` : who;
    let core = this.#cores.get(cacheKey);
    if (!core) {
      let token: string | undefined;
      if (who === 'owner') token = this.#daemon.ownerToken;
      else if (who === 'anonymous') token = undefined;
      else if (who === 'invalid') token = 'kwn_' + '0'.repeat(48);
      else {
        const m = /^\{(\w+)\}$/.exec(who);
        const v = m ? this.vars.get(m[1]!) : undefined;
        if (typeof v !== 'string') throw new Error(`conformance: unknown principal ${who}`);
        token = v;
      }
      core = new HttpCore({
        baseUrl: this.#daemon.baseUrl,
        ...(token !== undefined ? { token } : {}),
        ...(transport ? { transport } : {}),
        compatibility: 'manual',
        retry: { baseDelayMs: 10, maxDelayMs: 50 },
        timeoutMs: 20_000,
      });
      this.#cores.set(cacheKey, core);
    }
    return core;
  }

  #prepare(step: Step): PreparedCall {
    const path = subst(step.path!, this.vars) as string;
    const headers: Record<string, string> = {};
    for (const [k, v] of Object.entries(step.headers ?? {})) {
      const sv = subst(v, this.vars);
      headers[k] = typeof sv === 'string' ? sv : JSON.stringify(sv);
    }
    if (step.content_type) headers['content-type'] = step.content_type;
    const p: PreparedCall = {
      operationId: matchOperation(step.method!, path.split('?')[0]!),
      method: step.method!,
      pathAndQuery: path,
      headers,
      anonymousOk: true,
      anonymous: false,
    };
    if (step.raw_body !== undefined) p.body = step.raw_body;
    else if (step.body !== undefined) p.body = JSON.stringify(subst(step.body, this.vars));
    return p;
  }

  async #send(step: Step, transport?: Transport): Promise<Outcome> {
    const prepared = this.#prepare(step);
    if (prepared.operationId) this.operationsSeen.add(prepared.operationId);
    const core = this.#core(step.as, transport);
    try {
      const r = await core.execute(prepared);
      return { status: r.status, body: r.body };
    } catch (e) {
      if (e instanceof DaemonUnavailableError) return { transportUnavailable: true };
      if (e instanceof KaiwenError) {
        // the error object the SDK built is the evidence: rebuild the wire shape from its fields
        return {
          status: e.status,
          body: {
            error: {
              code: e.code,
              message: e.message,
              ...(e.field !== undefined ? { field: e.field } : {}),
              ...(e.expectedRevision !== undefined ? { expected_revision: e.expectedRevision } : {}),
              ...(e.currentRevision !== undefined ? { current_revision: e.currentRevision } : {}),
              ...(e.items.length > 0 ? { items: [...e.items] } : {}),
            },
          },
        };
      }
      throw e;
    }
  }

  #check(step: Step, out: Outcome): string | undefined {
    const ex = step.expect;
    if (!ex) return undefined;
    for (const k of Object.keys(ex)) if (!ALLOWED_EXPECT.has(k)) return `unknown expectation key ${k}`;
    if (ex['transport'] === 'unavailable') return out.transportUnavailable ? undefined : `expected the connection to fail, got status ${out.status}`;
    if (out.transportUnavailable) return 'unexpected transport failure';
    if (ex['status'] === undefined) return 'a checked step must state its status';
    if (out.status !== ex['status']) return `status ${out.status} != ${ex['status']}: ${JSON.stringify(out.body)}`;
    if (ex['code'] !== undefined && out.body?.error?.code !== ex['code']) return `code ${out.body?.error?.code} != ${ex['code']}`;
    const text = JSON.stringify(out.body ?? null);
    for (const [ptr, want] of Object.entries<any>(ex['equals'] ?? {})) {
      const got = pointer(out.body, ptr);
      try {
        if (!got.found) throw new Error('missing');
        deepStrictEqual(got.value, subst(want, this.vars));
      } catch {
        return `${ptr}: ${JSON.stringify(got.value)} != ${JSON.stringify(subst(want, this.vars))}`;
      }
    }
    for (const ptr of ex['present'] ?? []) { const g = pointer(out.body, ptr); if (!g.found || g.value === null) return `${ptr} is absent`; }
    for (const ptr of ex['absent'] ?? []) { const g = pointer(out.body, ptr); if (g.found && g.value !== null) return `${ptr} is present`; } // null counts as absent, as in the reference runner
    for (const ptr of ex['null'] ?? []) { const g = pointer(out.body, ptr); if (!g.found || g.value !== null) return `${ptr} must be present and null`; } // key present AND JSON null
    for (const [ptr, n] of Object.entries<any>(ex['length'] ?? {})) {
      const got = pointer(out.body, ptr);
      if (!got.found || !Array.isArray(got.value) || got.value.length !== n) return `${ptr}: length ${Array.isArray(got.value) ? got.value.length : 'n/a'} != ${n}`;
    }
    if (ex['contains'] !== undefined && !text.includes(ex['contains'])) return `response lacks ${ex['contains']}`;
    if (ex['not_contains'] !== undefined && text.includes(ex['not_contains'])) return `response contains ${ex['not_contains']}`;
    return undefined;
  }

  async runStep(step: Step): Promise<void> {
    if (step.action === 'stop_daemon') {
      this.#daemon.stop();
      return;
    }
    if (step.action === 'send_and_drop') {
      const err = await this.#send(step, new DropTransport()).then(() => undefined, (e) => e);
      // the SDK must surface a dropped write as an unknown outcome, never as success or as "not written"
      if (!(err instanceof UnknownOutcomeError) || err.reason !== 'aborted') throw new Error(`send_and_drop: expected UnknownOutcomeError(aborted), got ${err}`);
      return;
    }
    let out = await this.#send(step);
    let problem = this.#check(step, out);
    if (problem && step.eventually) {
      for (let i = 0; i < 50 && problem; i++) {
        await new Promise((r) => setTimeout(r, 100));
        out = await this.#send(step);
        problem = this.#check(step, out);
      }
    }
    if (problem) throw new Error(`${step.method} ${step.path}: ${problem}`);
    for (const [name, ptr] of Object.entries(step.save ?? {})) {
      const got = pointer(out.body, ptr);
      if (!got.found) throw new Error(`save ${name}: ${ptr} not found in ${JSON.stringify(out.body)}`);
      this.vars.set(name, got.value);
    }
  }
}

/** Every error code a case names must exist in the catalogue (the same rule the reference runner enforces). */
export function codesNamedBy(c: Case): string[] {
  return c.steps.flatMap((s) => (s.expect?.['code'] ? [s.expect['code'] as string] : []));
}
export const KNOWN_CODES = new Set(Object.keys(ERROR_CODES));

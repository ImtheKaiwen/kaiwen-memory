// Runs the shared language-neutral cases of sdks/fixtures/retry (format kaiwen-sdk-retry/1) through the real retry engine
// (HttpCore.execute) with a scripted transport. The Python SDK runs the same files.
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { inspect } from 'node:util';
import { HttpCore } from '../../src/core.js';
import { MemoriesApi } from '../../src/resources/memories.js';
import {
  ConfigurationError,
  CredentialContinuityError,
  DaemonUnavailableError,
  KaiwenError,
  KaiwenTransportError,
  TransportFailure,
  UnknownOutcomeError,
} from '../../src/errors.js';
import { OPERATIONS, type OperationId } from '../../src/generated/catalogue.js';
import type { Transport, TransportRequest, TransportResponse } from '../../src/transport.js';

const DIR = new URL('../../../fixtures/retry/', import.meta.url);
const token = (label: string) => `kwn_synthetic_fixture_token_${label}`;

interface Step { kind: string; [k: string]: unknown }
interface Case { id: string; description: string; operation: OperationId; mode: 'call' | 'paginate'; steps: Step[]; expect: Record<string, any> }
interface Config { max_attempts: number; max_retry_after_ms: number; timeout_ms: number }

const files = readdirSync(DIR).filter((f) => f.endsWith('.json')).sort();
const loaded = files.map((f) => ({ f, doc: JSON.parse(readFileSync(new URL(f, DIR), 'utf8')) as { format: string; config: Config; cases: Case[] } }));

function chain(e: unknown): unknown[] {
  const out: unknown[] = [];
  for (let c: any = e; c && out.length < 8; c = c.cause) out.push(c);
  return out;
}

async function run(c: Case, cfg: Config) {
  // split the steps into per-attempt plans
  interface Plan { token: string | 'RAISE' | 'HANG'; backoff?: 'cancel' | 'error'; result: Step }
  const plans: Plan[] = [];
  let tok = 'A';
  let pendingToken: string | undefined;
  let pendingBackoff: 'cancel' | 'error' | undefined;
  for (const s of c.steps) {
    if (s.kind === 'token_change') pendingToken = s.to as string;
    else if (s.kind === 'token_provider_failure') pendingToken = s.mode === 'raise' ? 'RAISE' : 'HANG';
    else if (s.kind === 'cancel_during_backoff') pendingBackoff = 'cancel';
    else if (s.kind === 'backoff_error') pendingBackoff = 'error';
    else {
      if (pendingToken !== undefined && pendingToken !== 'RAISE' && pendingToken !== 'HANG') tok = pendingToken;
      plans.push({ token: pendingToken ?? tok, ...(pendingBackoff ? { backoff: pendingBackoff } : {}), result: s });
      pendingToken = undefined;
      pendingBackoff = undefined;
    }
  }
  const ac = new AbortController();
  const sent: TransportRequest[] = [];
  const sleeps: number[] = [];
  let providerCalls = 0;
  let sleepCalls = 0;
  const transport: Transport = {
    async send(req): Promise<TransportResponse> {
      sent.push(req);
      const plan = plans[sent.length - 1];
      if (!plan) throw new Error('fixture exhausted: the SDK sent more attempts than the case defines');
      const r = plan.result;
      switch (r.kind) {
        case 'http': {
          const b = r.body;
          return { status: r.status as number, headers: (r.headers as Record<string, string>) ?? {}, body: b === undefined ? '' : typeof b === 'string' ? b : JSON.stringify(b) };
        }
        case 'transport_error_before_send':
          throw new TransportFailure('connect_failed', 'cannot connect');
        case 'transport_error_after_send':
          throw new TransportFailure(r.detail === 'timeout' ? 'timeout' : 'connection_lost', String(r.detail));
        case 'cancel_during_attempt':
          ac.abort();
          throw new TransportFailure('aborted', 'aborted');
        default:
          throw new Error(`unknown step ${r.kind}`);
      }
    },
  };
  const core = new HttpCore({
    baseUrl: 'http://127.0.0.1:1',
    tokenProvider: () => {
      const p = plans[providerCalls++];
      if (!p || p.token === 'RAISE') throw new Error(`provider failed holding ${token(tok)}`);
      if (p.token === 'HANG') return new Promise<string>(() => undefined);
      return token(p.token);
    },
    transport,
    compatibility: 'manual',
    timeoutMs: cfg.timeout_ms,
    retry: {
      maxAttempts: cfg.max_attempts,
      maxRetryAfterMs: cfg.max_retry_after_ms,
      random: () => 0.5,
      sleep: async (ms) => {
        const next = plans[sleepCalls + 1];
        sleepCalls++;
        if (next?.backoff === 'cancel') {
          ac.abort();
          throw ac.signal.reason;
        }
        if (next?.backoff === 'error') throw new Error('backoff failed');
        sleeps.push(ms);
      },
    },
  });
  let error: unknown;
  try {
    if (c.mode === 'paginate') {
      for await (const _ of new MemoriesApi(core).iterate('ws1', {}, { maxItems: 100, signal: ac.signal }));
    } else {
      const op = OPERATIONS[c.operation];
      const path: Record<string, string> = {};
      for (const m of op.path.matchAll(/\{([a-z_]+)\}/g)) path[m[1]!] = `${m[1]}-1`;
      await core.call(c.operation, { path, ...(op.method === 'GET' ? {} : { body: {} }) }, { signal: ac.signal });
    }
  } catch (e) {
    error = e;
  }
  return { error, sent, sleeps };
}

function outcomeOf(error: unknown): { outcome: string; code?: string } {
  if (error === undefined) return { outcome: 'Done' };
  if (error instanceof UnknownOutcomeError) return { outcome: 'UnknownOutcome' };
  if (error instanceof KaiwenError) return { outcome: 'Error', code: error.code };
  if (error instanceof DaemonUnavailableError) return { outcome: 'DaemonUnavailable' };
  if (error instanceof CredentialContinuityError) return { outcome: 'CredentialContinuity' };
  if (error instanceof ConfigurationError) return { outcome: 'CredentialError' };
  if (error instanceof KaiwenTransportError) return { outcome: 'TransportError' };
  return { outcome: `Unexpected(${(error as Error)?.name})` };
}

describe('shared retry fixtures kaiwen-sdk-retry/1', () => {
  it('finds the fixture files', () => {
    expect(loaded.length).toBeGreaterThanOrEqual(8);
    for (const { doc } of loaded) expect(doc.format).toBe('kaiwen-sdk-retry/1');
    expect(loaded.reduce((n, l) => n + l.doc.cases.length, 0)).toBeGreaterThanOrEqual(250);
  });

  for (const { f, doc } of loaded) {
    describe(f, () => {
      for (const c of doc.cases) {
        it(c.id, async () => {
          const { error, sent, sleeps } = await run(c, doc.config);
          const got = outcomeOf(error);
          const e = c.expect;
          expect({ attempts: sent.length, ...got }, c.description).toMatchObject({ attempts: e.attempts_sent, outcome: e.outcome, ...(e.code ? { code: e.code } : {}) });
          expect(chain(error).some((x) => x instanceof CredentialContinuityError), 'continuity_stopped').toBe(e.continuity_stopped);
          if (e.sleeps_ms) expect(sleeps).toEqual(e.sleeps_ms);
          // invariants
          const op = OPERATIONS[c.operation];
          if (op.retry === 'never') expect(sent.length).toBeLessThanOrEqual(1);
          if (op.idempotencyKey) expect(new Set(sent.map((r) => r.headers['Idempotency-Key'])).size).toBe(1);
          if (op.method !== 'GET' && !(op.retry === 'safe')) expect(new Set(sent.map((r) => r.headers['authorization'])).size).toBeLessThanOrEqual(1);
          // no credential anywhere in what the caller receives
          if (error) {
            for (const x of chain(error)) {
              const text = [(x as Error).message, (x as Error).stack, String(x), inspect(x, { depth: 6 })].join('\n');
              expect(text).not.toContain('kwn_synthetic_fixture_token');
            }
          }
        });
      }
    });
  }
});

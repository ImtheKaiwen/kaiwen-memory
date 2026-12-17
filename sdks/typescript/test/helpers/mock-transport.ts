// MOCK transport: scripted answers, no network, no daemon. Tests that use it are labelled "(mock)".
import { TransportFailure, type TransportFailureKind } from '../../src/errors.js';
import type { Transport, TransportRequest, TransportResponse } from '../../src/transport.js';

export type Step = TransportResponse | TransportFailure | ((req: TransportRequest) => TransportResponse | Promise<TransportResponse>);

export class MockTransport implements Transport {
  readonly requests: TransportRequest[] = [];
  readonly #steps: Step[];
  constructor(steps: Step[]) {
    this.#steps = [...steps];
  }
  async send(req: TransportRequest): Promise<TransportResponse> {
    this.requests.push(req);
    const s = this.#steps.length > 1 ? this.#steps.shift()! : this.#steps[0]!;
    if (s instanceof TransportFailure) throw s;
    return typeof s === 'function' ? s(req) : s;
  }
}

export function json(status: number, body: unknown, headers: Record<string, string> = {}): TransportResponse {
  return { status, headers: { 'content-type': 'application/json', ...headers }, body: JSON.stringify(body) };
}

export function apiError(status: number, code: string, extra: Record<string, unknown> = {}, headers: Record<string, string> = {}): TransportResponse {
  return json(status, { error: { code, message: `mock ${code}`, ...extra } }, headers);
}

export const fail = (kind: TransportFailureKind, message = kind) => new TransportFailure(kind, message);

export const noSleep = { sleep: async () => undefined, random: () => 0.5 };

export const HEALTH_OK = json(200, { status: 'ok', version: '0.1.0', api_version: 'v1', schema_version: 20 });

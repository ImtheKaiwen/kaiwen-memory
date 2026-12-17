import type { CallOptions, HttpCore } from '../core.js';
import { CredentialScope } from '../secret.js';
import { ConfigurationError, ProtocolError } from '../errors.js';

export type { CallOptions };

export abstract class Resource {
  protected readonly core: HttpCore;
  constructor(core: HttpCore) {
    this.core = core;
  }
}

export function requireId(name: string, v: unknown): string {
  if (typeof v !== 'string' || v === '') throw new ConfigurationError(`${name} must be a non-empty string`);
  return v;
}

export function requireRevision(name: string, v: unknown): number {
  if (typeof v !== 'number' || !Number.isSafeInteger(v) || v < 0) {
    throw new ConfigurationError(`${name} must be a non-negative integer (no blind overwrite: read the current revision first)`);
  }
  return v;
}

export interface PageOptions extends CallOptions {
  /** REQUIRED upper bound on the number of items the iterator yields. There is no unbounded "fetch all". */
  maxItems: number;
}

/**
 * Follows `next_cursor` page by page. Yields at most `maxItems` items and never requests more
 * than still needed; stops when the daemon returns no cursor.
 */
export async function* paginate<T>(
  fetchPage: (limit: number | undefined, cursor: string | undefined, callOptions: CallOptions) => Promise<{ items: T[]; next_cursor?: string | null }>,
  pageSize: number | undefined,
  options: PageOptions,
): AsyncGenerator<T, void, undefined> {
  const max = options.maxItems;
  if (!Number.isSafeInteger(max) || max < 1) throw new ConfigurationError('maxItems is required and must be a positive integer');
  const scoped: CallOptions = { ...options, credentialScope: new CredentialScope() }; // one principal for the whole walk
  let remaining = max;
  let cursor: string | undefined;
  const seen = new Set<string>();
  while (remaining > 0) {
    const want = Math.min(pageSize ?? 100, remaining, 200);
    const page = await fetchPage(want, cursor, scoped);
    for (const item of page.items) {
      if (remaining === 0) return;
      remaining -= 1;
      yield item;
    }
    const next = page.next_cursor ?? undefined;
    if (next === undefined || next === '') return;
    if (seen.has(next)) throw new ProtocolError('the daemon returned a cursor twice; stopping to avoid an endless loop');
    seen.add(next);
    cursor = next;
  }
}

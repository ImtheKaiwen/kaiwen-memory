import { describe, expect, it } from 'vitest';
import { ConfigurationError, KaiwenMemory, ProtocolError } from '../../src/index.js';
import { json, MockTransport } from '../helpers/mock-transport.js';

function paged(total: number, pageSize: number) {
  return (req: { url: string }) => {
    const u = new URL(req.url);
    const limit = Math.min(Number(u.searchParams.get('limit') ?? pageSize), pageSize);
    const start = Number(u.searchParams.get('cursor') ?? 0);
    const items = Array.from({ length: Math.max(0, Math.min(limit, total - start)) }, (_, i) => ({ id: `m${start + i}` }));
    const next = start + items.length < total ? String(start + items.length) : undefined;
    return json(200, { items, ...(next ? { next_cursor: next } : {}) });
  };
}
const client = (t: MockTransport) => new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1', token: 'kwn_t', transport: t, compatibility: 'manual', retry: false });

describe('pagination iterators (mock)', () => {
  it('walks every page and stops without a cursor', async () => {
    const t = new MockTransport([paged(5, 2) as never]);
    const ids: string[] = [];
    for await (const m of client(t).memories.iterate('ws', { limit: 2 }, { maxItems: 100 })) ids.push((m as any).id);
    expect(ids).toEqual(['m0', 'm1', 'm2', 'm3', 'm4']);
    expect(t.requests).toHaveLength(3);
  });

  it('next_cursor: null on the last page (contract 1.2.0: always present, null when last) ends the walk', async () => {
    const t = new MockTransport([json(200, { items: [{ id: 'a' }], next_cursor: 'c1' }), json(200, { items: [{ id: 'b' }], next_cursor: null })]);
    const ids: string[] = [];
    for await (const m of client(t).memories.iterate('ws', {}, { maxItems: 100 })) ids.push((m as any).id);
    expect(ids).toEqual(['a', 'b']);
    expect(t.requests).toHaveLength(2);
  });

  it('maxItems bounds the result and the requested page size', async () => {
    const t = new MockTransport([paged(50, 200) as never]);
    const out: unknown[] = [];
    for await (const m of client(t).memories.iterate('ws', {}, { maxItems: 3 })) out.push(m);
    expect(out).toHaveLength(3);
    expect(t.requests).toHaveLength(1);
    expect(new URL(t.requests[0]!.url).searchParams.get('limit')).toBe('3');
  });

  it('requires a positive integer maxItems (no fetch-all)', async () => {
    const t = new MockTransport([paged(1, 1) as never]);
    for (const bad of [undefined, 0, -1, 1.5, Infinity] as any[]) {
      await expect((async () => { for await (const _ of client(t).memories.iterate('ws', {}, { maxItems: bad })); })()).rejects.toThrow(ConfigurationError);
    }
    expect(t.requests).toHaveLength(0);
  });

  it('never asks for more than 200 per page', async () => {
    const t = new MockTransport([paged(1, 1) as never]);
    for await (const _ of client(t).memories.iterate('ws', { limit: 5000 }, { maxItems: 1000 }));
    expect(new URL(t.requests[0]!.url).searchParams.get('limit')).toBe('200');
  });

  it('a repeated cursor is a protocol error, not an endless loop', async () => {
    const t = new MockTransport([json(200, { items: [{ id: 'a' }], next_cursor: 'same' })]);
    await expect((async () => { for await (const _ of client(t).memories.iterate('ws', {}, { maxItems: 100 })); })()).rejects.toBeInstanceOf(ProtocolError);
  });

  it('search and commits iterate the same way and carry the query in the body / params', async () => {
    const ts = new MockTransport([json(200, { items: [{ memory: { id: 'a' }, score: 1 }], next_cursor: 'c1' }), json(200, { items: [{ memory: { id: 'b' }, score: 0.5 }] })]);
    const hits: unknown[] = [];
    for await (const h of client(ts).search.iterate('ws', { query: 'alpha' }, { maxItems: 10 })) hits.push(h);
    expect(hits).toHaveLength(2);
    expect(JSON.parse(ts.requests[1]!.body!)).toMatchObject({ query: 'alpha', cursor: 'c1' });
    const tc = new MockTransport([paged(3, 2) as never]);
    const cs: unknown[] = [];
    for await (const x of client(tc).commits.iterate('ws', { memory_id: 'm' }, { maxItems: 5 })) cs.push(x);
    expect(cs).toHaveLength(3);
    expect(new URL(tc.requests[0]!.url).searchParams.get('memory_id')).toBe('m');
  });

  it('a user abort stops iteration between pages', async () => {
    const t = new MockTransport([json(200, { items: [{ id: 'a' }], next_cursor: 'c' })]);
    const ac = new AbortController();
    const got: unknown[] = [];
    const run = (async () => { for await (const m of client(t).memories.iterate('ws', {}, { maxItems: 10, signal: ac.signal })) { got.push(m); ac.abort(); } })();
    await expect(run).rejects.toThrow();
    expect(got).toHaveLength(1);
  });
});

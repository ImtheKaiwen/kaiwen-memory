import { describe, expect, it } from 'vitest';
import { MockPlatformAdapter, SYNTHETIC_CONNECTION } from '../src';

describe('MockPlatformAdapter', () => {
  it('answers NOT_FOUND for an operation without a synthetic handler', async () => {
    const r = await new MockPlatformAdapter().call({ operationId: 'get_memory' });
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error.code).toBe('NOT_FOUND');
  });

  it('routes calls to handlers and records them', async () => {
    const a = new MockPlatformAdapter({
      handlers: { health: () => ({ ok: true, status: 200, data: { status: 'ok' } }) },
    });
    const r = await a.call<{ status: string }>({ operationId: 'health' });
    expect(r).toMatchObject({ ok: true, data: { status: 'ok' } });
    expect(a.calls).toHaveLength(1);
  });

  it('reports an unavailable daemon as an error, never as empty data', async () => {
    const a = new MockPlatformAdapter({
      connection: { state: 'unavailable', reason: 'not_running' },
    });
    const r = await a.call({ operationId: 'list_memories' });
    expect(r).toMatchObject({ ok: false, error: { code: 'DAEMON_UNAVAILABLE' } });
  });

  it('does not run a cancelled call', async () => {
    const c = new AbortController();
    c.abort();
    const a = new MockPlatformAdapter({
      handlers: { x: () => ({ ok: true, status: 200, data: 1 }) },
    });
    const r = await a.call({ operationId: 'x', signal: c.signal });
    expect(r).toMatchObject({ ok: false, error: { code: 'ABORTED' } });
  });

  it('accepts only http(s) external links', async () => {
    const a = new MockPlatformAdapter();
    await a.openExternal('https://example.org/docs');
    await expect(a.openExternal('javascript:alert(1)')).rejects.toThrow();
    await expect(a.openExternal('file:///etc/passwd')).rejects.toThrow();
    await expect(a.openExternal('not a url')).rejects.toThrow();
    expect(a.openedLinks).toEqual(['https://example.org/docs']);
  });

  it('notifies subscribers and supports unsubscribe', () => {
    const a = new MockPlatformAdapter();
    const seen: string[] = [];
    const off = a.subscribeConnection((c) => seen.push(c.state));
    a.setConnection({ state: 'unavailable', reason: 'unknown' });
    off();
    a.setConnection({ state: 'connecting' });
    expect(seen).toEqual(['unavailable']);
    const themes: string[] = [];
    a.subscribeSystemTheme((t) => themes.push(t));
    a.setSystemTheme('dark');
    expect(themes).toEqual(['dark']);
  });
});

describe('synthetic connection', () => {
  it('reports the contract version of the bundled catalogue', async () => {
    const { readFileSync } = await import('node:fs');
    const { join } = await import('node:path');
    const catalogue = JSON.parse(
      readFileSync(join(__dirname, '../../../contracts/api-catalogue.json'), 'utf8'),
    ) as { versions: { contract: { value: string } } };
    expect(SYNTHETIC_CONNECTION).toMatchObject({
      expectedContractVersion: catalogue.versions.contract.value,
    });
  });
});

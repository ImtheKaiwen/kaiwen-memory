import { describe, expect, it } from 'vitest';
import { ConfigurationError, KaiwenMemory } from '../../src/index.js';
import { isLoopbackHost, parseBaseUrl } from '../../src/loopback.js';

describe('loopback policy (unit)', () => {
  it.each(['http://127.0.0.1:7878', 'http://localhost:1', 'http://[::1]:9', 'http://127.1.2.3:5', 'http://2130706433:80'])(
    'accepts %s',
    (u) => {
      expect(() => parseBaseUrl(u, false)).not.toThrow();
    },
  );

  it.each([
    'http://example.com',
    'http://127.0.0.1.evil.example',
    'http://localhost.evil.example',
    'http://192.168.1.10:7878',
    'http://10.0.0.1',
    'http://0.0.0.0:1',
    'http://[::ffff:8.8.8.8]',
    'http://[2001:db8::1]',
  ])('refuses %s unless allowNonLoopback', (u) => {
    expect(() => parseBaseUrl(u, false)).toThrow(ConfigurationError);
    expect(() => parseBaseUrl(u, true)).not.toThrow();
  });

  it.each(['ftp://127.0.0.1', 'file:///etc/passwd', 'not a url', 'http://user:pw@127.0.0.1', 'http://127.0.0.1/v1', 'http://127.0.0.1/?a=1', 'http://127.0.0.1/#x'])(
    'always refuses %s',
    (u) => {
      expect(() => parseBaseUrl(u, true)).toThrow(ConfigurationError);
    },
  );

  it('does not echo credentials from a URL into the error', () => {
    try {
      parseBaseUrl('http://user:hunter2@127.0.0.1', false);
    } catch (e) {
      expect(String(e)).not.toContain('hunter2');
    }
  });

  it('isLoopbackHost edge cases', () => {
    expect(isLoopbackHost('127.255.255.254')).toBe(true);
    expect(isLoopbackHost('128.0.0.1')).toBe(false);
    expect(isLoopbackHost('LOCALHOST')).toBe(true);
  });

  it('the client constructor enforces it', () => {
    expect(() => new KaiwenMemory({ baseUrl: 'http://example.com', token: 'kwn_abc' })).toThrow(/loopback/);
    expect(() => new KaiwenMemory({ baseUrl: 'http://example.com', token: 'kwn_abc', allowNonLoopback: true })).not.toThrow();
    expect(() => new KaiwenMemory({ baseUrl: 'http://127.0.0.1:1' } as never)).not.toThrow();
    expect(() => new KaiwenMemory({} as never)).toThrow(ConfigurationError);
  });
});

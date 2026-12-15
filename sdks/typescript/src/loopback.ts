import { ConfigurationError } from './errors.js';

/** True for `localhost`, `127.0.0.0/8` and `[::1]` (after URL normalisation, so `2130706433` is `127.0.0.1`). */
export function isLoopbackHost(hostname: string): boolean {
  const h = hostname.toLowerCase();
  if (h === 'localhost') return true;
  if (h === '[::1]') return true;
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (m) {
    const parts = m.slice(1).map(Number);
    return parts.every((p) => p <= 255) && parts[0] === 127;
  }
  return false;
}

/**
 * Validates and normalises the daemon base URL. The result has no trailing slash.
 * Non-loopback hosts are refused unless `allowNonLoopback` is true. A URL with credentials,
 * a path, a query or a fragment is always refused.
 */
export function parseBaseUrl(input: string, allowNonLoopback: boolean): URL {
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    throw new ConfigurationError('baseUrl is not a valid absolute URL');
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') {
    throw new ConfigurationError('baseUrl must use http: or https:');
  }
  if (url.username !== '' || url.password !== '') {
    throw new ConfigurationError('baseUrl must not contain credentials');
  }
  if ((url.pathname !== '/' && url.pathname !== '') || url.search !== '' || url.hash !== '') {
    throw new ConfigurationError('baseUrl must be an origin only (no path, query or fragment)');
  }
  if (!allowNonLoopback && !isLoopbackHost(url.hostname)) {
    throw new ConfigurationError(
      `baseUrl host ${JSON.stringify(url.hostname)} is not a loopback address; the daemon is local-only. ` +
        'Set allowNonLoopback: true only if you understand that the bearer token then crosses the network.',
    );
  }
  return url;
}

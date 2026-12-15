import { createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import { inspect } from 'node:util';

const MASK = '[REDACTED]';

/**
 * Holds a credential so that it cannot leak through `toString`, `JSON.stringify`, `util.inspect`,
 * template strings, enumeration or error messages. Only `reveal()` returns the value.
 */
export class Secret {
  readonly #value: string;
  constructor(value: string) {
    this.#value = value;
  }
  reveal(): string {
    return this.#value;
  }
  toString(): string {
    return MASK;
  }
  toJSON(): string {
    return MASK;
  }
  [inspect.custom](): string {
    return `Secret(${MASK})`;
  }
}

/** A credential source: a literal token or a function called before every request (rotation). */
export type TokenSource = string | (() => string | Promise<string>);

const TOKEN_RE = /^[\x21-\x7e]+$/; // printable ASCII, no whitespace or control characters (no header injection)

export function assertTokenShape(token: unknown): asserts token is string {
  if (typeof token !== 'string' || token.length === 0 || token.length > 4096 || !TOKEN_RE.test(token)) {
    throw new TypeError('credential is not a valid bearer token (must be a non-empty printable ASCII string)');
  }
}

const FINGERPRINT_KEY = randomBytes(32); // per process, in memory only: a fingerprint cannot be compared across processes or reversed to a token

/**
 * Remembers a non-reversible fingerprint (HMAC-SHA-256 under a random per-process key) of the first credential used
 * within one scope (one logical write, or one pagination) and answers whether a later credential is the same one.
 * The token itself is never stored here.
 */
export class CredentialScope {
  #fp: Buffer | undefined;
  get established(): boolean {
    return this.#fp !== undefined;
  }
  /** First call records and accepts; later calls accept only the same credential. */
  accept(token: string): boolean {
    const fp = createHmac('sha256', FINGERPRINT_KEY).update(token).digest();
    if (this.#fp === undefined) {
      this.#fp = fp;
      return true;
    }
    return timingSafeEqual(this.#fp, fp);
  }
  toString(): string {
    return 'CredentialScope';
  }
  toJSON(): string {
    return 'CredentialScope';
  }
  [inspect.custom](): string {
    return 'CredentialScope';
  }
}

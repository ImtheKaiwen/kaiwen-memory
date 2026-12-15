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

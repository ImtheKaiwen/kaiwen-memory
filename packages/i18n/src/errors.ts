import type { en } from './catalogs/en';

type CodeKey = keyof typeof en.errors.codes;

/** Every translation key an API error can map to. */
export type ErrorMessageKey =
  | `errors.codes.${CodeKey}`
  | 'errors.daemonUnavailable'
  | 'errors.aborted'
  | 'errors.status.4xx'
  | 'errors.status.5xx'
  | 'errors.status.other';

/** Generic API error codes that have a translated message (the stable, cross-domain ones). */
export const GENERIC_ERROR_CODES = [
  'INVALID_ARGUMENT',
  'UNAUTHENTICATED',
  'FORBIDDEN',
  'NOT_FOUND',
  'CONFLICT',
  'ALREADY_EXISTS',
  'IDEMPOTENCY_MISMATCH',
  'PAYLOAD_TOO_LARGE',
  'QUEUE_FULL',
  'TIMEOUT',
  'INTERNAL',
  'RATE_LIMITED',
  'REQUEST_TIMEOUT',
  'HEADERS_TOO_LARGE',
  'NOT_IMPLEMENTED',
  'METHOD_NOT_ALLOWED',
  'UNSUPPORTED_MEDIA_TYPE',
] as const satisfies readonly CodeKey[];

/** Codes with their own message because they change what may be shown (they also trigger cache discards). */
export const STATE_ERROR_CODES = [
  'AUTHORIZATION_CHANGED',
  'PRINCIPAL_REVOKED',
  'CONSENT_NOT_CURRENT',
  'MEMORY_REDACTED',
  'REDACTION_PENDING',
  'SESSION_PURGED',
  'CONVERSATION_PURGED',
] as const satisfies readonly CodeKey[];

/** Every API error code that has a translated message of its own. */
export const MAPPED_ERROR_CODES: readonly string[] = [...GENERIC_ERROR_CODES, ...STATE_ERROR_CODES];

const GENERIC = new Set<string>(MAPPED_ERROR_CODES);

export interface ErrorLike {
  code?: string | undefined;
  status?: number | undefined;
}

/**
 * Maps an API error to a translation key. A known generic code wins; a client-side condition has its own key;
 * any other code (a domain code, or one added later) falls back by HTTP status class, never by guessing.
 */
export function errorMessageKey(error: ErrorLike): ErrorMessageKey {
  const code = error.code;
  if (code !== undefined && GENERIC.has(code)) return `errors.codes.${code as CodeKey}`;
  if (code === 'DAEMON_UNAVAILABLE') return 'errors.daemonUnavailable';
  if (code === 'ABORTED') return 'errors.aborted';
  const status = error.status ?? 0;
  if (status >= 400 && status < 500) return 'errors.status.4xx';
  if (status >= 500 && status < 600) return 'errors.status.5xx';
  return 'errors.status.other';
}

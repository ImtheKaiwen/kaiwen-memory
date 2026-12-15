import { ERROR_CODES, type ErrorInfo } from './generated/catalogue.js';

/** Root of every error this SDK throws deliberately. */
export class KaiwenSdkError extends Error {
  constructor(message: string, options?: { cause?: unknown }) {
    super(message, options);
    this.name = new.target.name;
  }
}

/** Misuse detected on the client side before anything was sent (bad argument, bad base URL, missing credential). */
export class ConfigurationError extends KaiwenSdkError {}

/** The runtime is a browser, web view or worker. The daemon rejects every request with an `Origin` header; see README. */
export class UnsupportedEnvironmentError extends ConfigurationError {}

/** The daemon answered, but speaks an API generation this SDK does not support. */
export class IncompatibleDaemonError extends KaiwenSdkError {
  readonly supported: string;
  readonly reported: string | undefined;
  constructor(supported: string, reported: string | undefined) {
    super(
      `daemon reports api_version ${JSON.stringify(reported)}, this SDK supports ${JSON.stringify(supported)} only`,
    );
    this.supported = supported;
    this.reported = reported;
  }
}

export interface KaiwenErrorInit {
  code: string;
  status: number;
  message: string;
  field?: string | null;
  items?: readonly string[] | null;
  expectedRevision?: number | null;
  currentRevision?: number | null;
  retryAfterMs?: number | null | undefined;
}

/**
 * An error the daemon reported (HTTP status >= 400 with the documented error body).
 * Codes the SDK does not know (domain codes, or codes added later) are kept verbatim on `code`.
 * `status` is always the HTTP status; an unknown code must be handled by its status and is never retried.
 */
export class KaiwenError extends KaiwenSdkError {
  readonly code: string;
  readonly status: number;
  readonly field: string | undefined;
  readonly items: readonly string[];
  readonly expectedRevision: number | undefined;
  readonly currentRevision: number | undefined;
  /** Parsed `Retry-After` in milliseconds, when the daemon sent one. */
  readonly retryAfterMs: number | undefined;

  constructor(init: KaiwenErrorInit) {
    super(init.message);
    this.code = init.code;
    this.status = init.status;
    this.field = init.field ?? undefined;
    this.items = init.items ?? [];
    this.expectedRevision = init.expectedRevision ?? undefined;
    this.currentRevision = init.currentRevision ?? undefined;
    this.retryAfterMs = init.retryAfterMs ?? undefined;
  }

  /** True when the code is in the contract catalogue this SDK was generated from. */
  get known(): boolean {
    return Object.prototype.hasOwnProperty.call(ERROR_CODES, this.code);
  }

  /** The catalogue entry (status, retry rule, outcome_unknown) for a known code. */
  get catalogue(): ErrorInfo | undefined {
    return this.known ? ERROR_CODES[this.code as keyof typeof ERROR_CODES] : undefined;
  }
}

export class InvalidArgumentError extends KaiwenError {}
export class UnauthenticatedError extends KaiwenError {}
export class ForbiddenError extends KaiwenError {}
export class NotFoundError extends KaiwenError {}
/** Stale `expected_revision`. Carries `expectedRevision` and `currentRevision`. Never retried; reconcile, then send a new request. */
export class ConflictError extends KaiwenError {}
export class AlreadyExistsError extends KaiwenError {}
export class IdempotencyMismatchError extends KaiwenError {}
export class PayloadTooLargeError extends KaiwenError {}
/** 503: nothing was admitted. */
export class QueueFullError extends KaiwenError {}
export class RateLimitedError extends KaiwenError {}
/** The daemon's own `TIMEOUT` (504) on an operation without an unknown outcome (a read). */
export class ServerTimeoutError extends KaiwenError {}
/** The daemon's `INTERNAL` (500) on a read. */
export class InternalServerError extends KaiwenError {}

const BY_CODE: Record<string, new (init: KaiwenErrorInit) => KaiwenError> = {
  INVALID_ARGUMENT: InvalidArgumentError,
  UNAUTHENTICATED: UnauthenticatedError,
  FORBIDDEN: ForbiddenError,
  NOT_FOUND: NotFoundError,
  CONFLICT: ConflictError,
  ALREADY_EXISTS: AlreadyExistsError,
  IDEMPOTENCY_MISMATCH: IdempotencyMismatchError,
  PAYLOAD_TOO_LARGE: PayloadTooLargeError,
  QUEUE_FULL: QueueFullError,
  RATE_LIMITED: RateLimitedError,
  TIMEOUT: ServerTimeoutError,
  INTERNAL: InternalServerError,
};

/** Maps an error body to the most specific class; unknown and domain codes become a plain `KaiwenError`. */
export function makeKaiwenError(init: KaiwenErrorInit): KaiwenError {
  const Cls = Object.prototype.hasOwnProperty.call(BY_CODE, init.code) ? BY_CODE[init.code]! : KaiwenError;
  return new Cls(init);
}

/** Failure without a daemon answer (connection, timeout, abort, unreadable response). */
export class KaiwenTransportError extends KaiwenSdkError {}

/** The connection could not be established (refused, unreachable). Nothing was sent. Distinct from `NotFoundError`. */
export class DaemonUnavailableError extends KaiwenTransportError {}
export class RequestTimeoutError extends KaiwenTransportError {}
export class RequestAbortedError extends KaiwenTransportError {}
export class ConnectionLostError extends KaiwenTransportError {}
/** The daemon answered with something that is not the documented shape (read operations). */
export class ProtocolError extends KaiwenTransportError {}

/**
 * A logical call was stopped because the credential could not be proven to be the same one as at the first attempt
 * (the token provider returned another token, failed or timed out before a retry; or the principal changed mid-pagination).
 * Nothing was sent after the stop. `cause` is a sanitized description, never the token. For a write that may already have
 * been delivered, an `UnknownOutcomeError` is thrown instead and carries this error as its `cause`.
 */
export class CredentialContinuityError extends KaiwenSdkError {
  /** The last error the daemon returned for this call before the stop, if any. */
  readonly prior: KaiwenError | undefined;
  constructor(message: string, options?: { cause?: unknown; prior?: KaiwenError | undefined }) {
    super(message, options?.cause === undefined ? undefined : { cause: options.cause });
    this.prior = options?.prior;
  }
}

export type UnknownOutcomeReason =
  | 'timeout'
  | 'aborted'
  | 'connection_lost'
  | 'malformed_response'
  | 'server_timeout'
  | 'server_internal'
  | 'unrecognised_response';

/**
 * A write may or may not have been applied. This is never "not written" and nothing is rolled back.
 * If `idempotencyKey` is set the operation honours it: repeating the SAME call with that key returns
 * the first outcome (`replayed: true`) or applies it once. Otherwise inspect the state (read it back) before acting.
 */
export class UnknownOutcomeError extends KaiwenTransportError {
  readonly reason: UnknownOutcomeReason;
  readonly operationId: string;
  readonly idempotencyKey: string | undefined;
  /** True when a repeat with `idempotencyKey` is safe. */
  readonly resolvableByRepeat: boolean;
  /** The daemon's own error for `server_timeout` / `server_internal`. */
  readonly apiError: KaiwenError | undefined;

  constructor(init: {
    reason: UnknownOutcomeReason;
    operationId: string;
    idempotencyKey?: string | undefined;
    resolvableByRepeat: boolean;
    apiError?: KaiwenError | undefined;
    cause?: unknown;
  }) {
    super(
      `outcome of ${init.operationId} is unknown (${init.reason}); the write may have been applied. ` +
        (init.resolvableByRepeat
          ? 'Repeat the call with the same idempotency key, or read the state back.'
          : 'Read the state back before repeating it.'),
      init.cause === undefined ? undefined : { cause: init.cause },
    );
    this.reason = init.reason;
    this.operationId = init.operationId;
    this.idempotencyKey = init.idempotencyKey;
    this.resolvableByRepeat = init.resolvableByRepeat;
    this.apiError = init.apiError;
  }
}

export type TransportFailureKind = 'connect_failed' | 'timeout' | 'aborted' | 'connection_lost' | 'response_too_large';

/** Thrown by a `Transport`. `connect_failed` promises nothing was sent; every other kind may have been delivered. */
export class TransportFailure extends Error {
  readonly kind: TransportFailureKind;
  constructor(kind: TransportFailureKind, message: string, options?: { cause?: unknown }) {
    super(message, options);
    this.name = 'TransportFailure';
    this.kind = kind;
  }
}

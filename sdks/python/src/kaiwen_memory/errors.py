"""Error types of the Kaiwen Memory SDK.

Every failure raised by the SDK is a :class:`KaiwenError`. Server errors keep the stable
machine ``code`` (never the human ``message``) as their identity; a code the SDK does not
know is represented by :class:`DomainError` with the code preserved, so errors introduced by
a later additive contract version remain usable.
"""

from __future__ import annotations

from typing import Any


class KaiwenError(Exception):
    """Base class of every SDK error.

    Attributes mirror the error object of the API (``code``, ``message``, ``field``,
    ``items``, ``expected_revision``, ``current_revision``) plus the HTTP ``status``.
    ``operation`` names the contract operation when known. Credentials are never part of
    an error message or attribute.
    """

    def __init__(
        self,
        message: str,
        *,
        code: str | None = None,
        status: int | None = None,
        field: str | None = None,
        items: Any = None,
        expected_revision: int | None = None,
        current_revision: int | None = None,
        retry_after: float | None = None,
        operation: str | None = None,
    ) -> None:
        super().__init__(message)
        self.message = message
        self.code = code
        self.status = status
        self.field = field
        self.items = items
        self.expected_revision = expected_revision
        self.current_revision = current_revision
        self.retry_after = retry_after
        self.operation = operation

    def __str__(self) -> str:
        head = self.code or type(self).__name__
        if self.status is not None:
            head = f"{head} ({self.status})"
        return f"{head}: {self.message}"


class ConfigurationError(KaiwenError):
    """The client was configured in a way the SDK refuses (for example a non-loopback host)."""


class CompatibilityError(KaiwenError):
    """The daemon reports an API version this SDK does not support."""


# --- errors the daemon reported -------------------------------------------------------------


class InvalidArgument(KaiwenError):
    """400 INVALID_ARGUMENT: the request is malformed; ``field`` names the culprit."""


class Unauthenticated(KaiwenError):
    """401 UNAUTHENTICATED: missing, unknown, revoked or expired credential."""


class Forbidden(KaiwenError):
    """403 FORBIDDEN: the principal lacks the required grant."""


class NotFound(KaiwenError):
    """404 NOT_FOUND: absent, or not visible to the caller (the two are not distinguishable)."""


class Conflict(KaiwenError):
    """409 CONFLICT: a stale ``expected_revision``; see ``expected_revision``/``current_revision``.

    The SDK never fetches the latest revision and retries on its own.
    """


class AlreadyExists(KaiwenError):
    """409 ALREADY_EXISTS."""


class IdempotencyMismatch(KaiwenError):
    """422 IDEMPOTENCY_MISMATCH: the Idempotency-Key was used with a different request."""


class PayloadTooLarge(KaiwenError):
    """413 PAYLOAD_TOO_LARGE."""


class QueueFull(KaiwenError):
    """503 QUEUE_FULL: the daemon did not execute the request; try again later."""


class Timeout(KaiwenError):
    """504 TIMEOUT reported by the daemon (for a read; for a write see :class:`UnknownOutcome`)."""


class Internal(KaiwenError):
    """500 INTERNAL reported by the daemon (for a read; for a write see :class:`UnknownOutcome`)."""


class RateLimited(KaiwenError):
    """429 RATE_LIMITED; ``retry_after`` carries the Retry-After hint in seconds when sent."""


class DomainError(KaiwenError):
    """Any other server error code (domain codes such as ``CONSENT_NOT_CURRENT`` or codes added
    by a later contract). ``code`` and ``status`` are preserved; never retried automatically."""


# --- errors that happened on the way -------------------------------------------------------


class TransportError(KaiwenError):
    """The request could not be completed (connection, timeout, malformed response).

    ``reason`` is a short machine-readable tag; ``__cause__`` carries the underlying exception.
    """

    def __init__(self, message: str, *, reason: str = "transport", **kw: Any) -> None:
        super().__init__(message, **kw)
        self.reason = reason


class DaemonUnavailable(TransportError):
    """The connection was refused or never established: the request did not reach a daemon.

    Distinct from :class:`NotFound`. A stopped daemon is never reported as an empty vault.
    """


class UnknownOutcome(TransportError):
    """A write may or may not have been applied (timeout, connection lost after sending,
    malformed response, 500/504 from the daemon). Cancellation of a call is the same state:
    it is never a rollback.

    Resolve it by reading the state, or - when ``idempotency_key`` is set - by repeating the
    same call with that key (``replayed: true`` in the answer means it had been applied). Pass your own
    ``idempotency_key=`` to know it in advance; for a cancelled call the generated key is recorded in the
    exception's notes.
    """

    def __init__(self, message: str, *, idempotency_key: str | None = None, server_code: str | None = None, **kw: Any) -> None:
        kw.setdefault("reason", "unknown_outcome")
        super().__init__(message, **kw)
        self.idempotency_key = idempotency_key
        self.server_code = server_code


class CredentialContinuity(KaiwenError):
    """A logical call was stopped because its credential could not be proven to be the one of its first attempt.

    Raised when the ``token_provider`` returns another token, fails or times out before a retry of a write, or
    before the next page of a paginated read. Nothing was sent after the stop. ``prior`` is the last error the
    daemon answered for this call (if any); ``__cause__`` is a sanitized description, never a token. A write
    that may already have been delivered raises :class:`UnknownOutcome` instead, with this error as its cause.
    """

    def __init__(self, message: str, *, prior: KaiwenError | None = None, **kw: Any) -> None:
        super().__init__(message, **kw)
        self.prior = prior


_BY_CODE: dict[str, type[KaiwenError]] = {
    "INVALID_ARGUMENT": InvalidArgument,
    "UNAUTHENTICATED": Unauthenticated,
    "FORBIDDEN": Forbidden,
    "NOT_FOUND": NotFound,
    "CONFLICT": Conflict,
    "ALREADY_EXISTS": AlreadyExists,
    "IDEMPOTENCY_MISMATCH": IdempotencyMismatch,
    "PAYLOAD_TOO_LARGE": PayloadTooLarge,
    "QUEUE_FULL": QueueFull,
    "TIMEOUT": Timeout,
    "INTERNAL": Internal,
    "RATE_LIMITED": RateLimited,
}


def error_class_for(code: str | None) -> type[KaiwenError]:
    """The class for a server error code; unknown or absent codes map to :class:`DomainError`."""
    return _BY_CODE.get(code or "", DomainError)

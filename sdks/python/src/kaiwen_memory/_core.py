"""Transport-independent request/retry/error logic shared by the sync and async transports.

The sync and async transports only differ in how they send bytes and sleep; every decision
(what to retry, what an error means, whether an outcome is unknown) is made here, once.
"""

from __future__ import annotations

import json
import random
import re
import uuid
from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime
from typing import Any

import httpx2

from . import _catalogue
from ._config import RetryPolicy, Token
from .errors import (
    DaemonUnavailable,
    KaiwenError,
    TransportError,
    UnknownOutcome,
    error_class_for,
)

class SanitizedCause(Exception):
    """Stands in for a low-level exception: type name and message only, no request or response."""


RETRYABLE_KINDS = frozenset({"safe", "same_idempotency_key", "natural_key"})
IDEMPOTENCY_KEY_RE = re.compile(r"^[A-Za-z0-9._:-]{1,128}$")


@dataclass(frozen=True)
class OpInfo:
    """What the contract says about one operation."""

    operation_id: str | None
    method: str
    retry: str  # safe | same_idempotency_key | natural_key | never
    idempotency_key: bool = False
    expected_revision_required: bool = False
    cursor_pagination: bool = False
    write: bool | None = None  # explicit for raw calls; otherwise derived from the contract

    @property
    def retriable(self) -> bool:
        return self.retry in RETRYABLE_KINDS

    @property
    def is_write(self) -> bool:
        """A call whose lost outcome would be unknown (everything but the contract's `safe`)."""
        return self.write if self.write is not None else self.retry != "safe"


def info_for(operation_id: str) -> OpInfo:
    method, _path, _auth, retry, ik, er, cur = _catalogue.OPERATIONS[operation_id]
    return OpInfo(operation_id, method, retry, ik, er, cur)


def raw_info(method: str) -> OpInfo:
    """PRIVATE / test-only: an operation the SDK has no catalogue entry for (low-level path): never retried."""
    return OpInfo(None, method.upper(), "never", write=method.upper() not in ("GET", "HEAD"))


@dataclass
class Call:
    """One logical API call: built by a resource method, executed by a transport."""

    info: OpInfo
    kwargs: dict[str, Any]  # method/url/params/json/headers from the generated request builder
    parse: Callable[[Any], Any] | None = None
    idempotency_key: str | None = None
    # raw (low-level) calls may carry bytes instead of JSON
    content: bytes | None = None
    # raw calls report the HTTP status of a success as (status, value)
    with_status: bool = False

    def __post_init__(self) -> None:
        self._bind_operation_header()
        if self.idempotency_key is not None and not IDEMPOTENCY_KEY_RE.match(self.idempotency_key):
            raise ValueError("idempotency_key must be 1-128 characters of A-Z a-z 0-9 . _ : -")
        # one key per logical call, reused on every attempt
        if self.idempotency_key is None and self.info.idempotency_key:
            self.idempotency_key = "kwpy-" + uuid.uuid4().hex


def _bind_operation_header(self: Call) -> None:
    """MCP operation contract: with a ``Kaiwen-Operation`` header the Idempotency-Key MUST be exactly
    ``mcpop-<operation id>``; a different key is refused here, the header must be ASCII."""
    headers = self.kwargs.get("headers") or {}
    op = next((v for k, v in headers.items() if k.lower() == "kaiwen-operation"), None)
    ik_header = next((k for k in headers if k.lower() == "idempotency-key"), None)
    if op is None:
        return
    if not isinstance(op, str) or not op.isascii():
        raise ValueError("the Kaiwen-Operation header must be an ASCII string")
    try:
        op_id = json.loads(op)["id"]
    except (ValueError, KeyError, TypeError):
        raise ValueError("the Kaiwen-Operation header must be a JSON object with an 'id'") from None
    if not isinstance(op_id, str) or not op_id:
        raise ValueError("the Kaiwen-Operation id must be a non-empty string")
    want = "mcpop-" + op_id
    given = self.idempotency_key if self.idempotency_key is not None else (headers[ik_header] if ik_header else None)
    if given is not None and given != want:
        raise ValueError(f"with a Kaiwen-Operation header the Idempotency-Key must be exactly {want!r}")
    if ik_header:
        self.kwargs["headers"] = {k: v for k, v in headers.items() if k != ik_header}
    self.idempotency_key = want


Call._bind_operation_header = _bind_operation_header  # type: ignore[attr-defined]


def build_request(call: Call, token: Token | None, user_agent: str) -> dict[str, Any]:
    """Keyword arguments for ``httpx.Client.request``. The credential is added here and only here."""
    kw = dict(call.kwargs)
    headers = {"Accept": "application/json", "User-Agent": user_agent}
    headers.update({k: v for k, v in (kw.pop("headers", None) or {}).items() if v is not None})
    if call.idempotency_key is not None:
        headers["Idempotency-Key"] = call.idempotency_key
    if token is not None:
        headers["Authorization"] = "Bearer " + token.reveal()
    if call.content is not None:
        kw["content"] = call.content
    kw["headers"] = headers
    kw["method"] = str(kw["method"]).upper()
    return kw


def parse_retry_after(value: str | None) -> float | None:
    if not value:
        return None
    value = value.strip()
    if value.isdigit():
        return float(value)
    try:
        when = parsedate_to_datetime(value)
    except (TypeError, ValueError):
        return None
    if when.tzinfo is None:
        when = when.replace(tzinfo=timezone.utc)
    return max(0.0, (when - datetime.now(timezone.utc)).total_seconds())


@dataclass
class Done:
    value: Any


@dataclass
class Retry:
    delay: float
    why: str


@dataclass
class Fail:
    error: BaseException


Step = Done | Retry | Fail


@dataclass
class CallState:
    """Decides, attempt by attempt, whether a call is finished, repeated or failed."""

    call: Call
    policy: RetryPolicy
    token: Token | None = None
    rng: random.Random = field(default_factory=random.Random)
    attempt: int = 0
    maybe_delivered: bool = False  # some attempt of this (mutating) call may have reached the daemon

    def begin(self) -> None:
        self.attempt += 1

    # -- helpers --
    def _can_retry(self) -> bool:
        return self.call.info.retriable and self.attempt < self.policy.max_attempts

    def _backoff(self) -> float:
        d = min(self.policy.max_delay, self.policy.base_delay * (2 ** (self.attempt - 1)))
        return self.rng.uniform(d / 2, d)

    def _scrub_any(self, value: Any) -> Any:
        if isinstance(value, str):
            return self._scrub(value)
        if isinstance(value, list):
            return [self._scrub_any(v) for v in value]
        if isinstance(value, dict):
            return {self._scrub_any(k): self._scrub_any(v) for k, v in value.items()}
        return value

    def _scrub(self, text: str) -> str:
        if self.token is not None:
            text = text.replace(self.token.reveal(), "[credential]")
        return text

    def _fail(self, err: KaiwenError) -> Fail:
        """Once an attempt of a write may have been delivered, EVERY later failure is an unknown
        outcome (the last error stays as the cause): a definite-looking 503/409/refused on the
        retry says nothing about the first attempt, and the caller must not resubmit blindly."""
        if self.call.info.is_write and self.maybe_delivered and not isinstance(err, UnknownOutcome):
            return Fail(
                self._unknown_or_transport(
                    f"an earlier attempt may have been delivered; the last error was {type(err).__name__}" + (f" {err.code}" if err.code else ""),
                    "after_possible_delivery",
                    err,
                    server_code=err.code,
                    status=err.status,
                )
            )
        return Fail(err)

    def _chain(self, err: KaiwenError, cause: BaseException) -> None:
        """Attach the reason for ``err`` WITHOUT keeping an object that references the request
        (an httpx2 exception holds ``.request.headers`` with the Authorization header). SDK
        errors are already credential-free and chain as they are; anything else is replaced by
        a plain exception with the type name and the scrubbed message."""
        if not isinstance(cause, KaiwenError):
            cause = SanitizedCause(self._scrub(f"{type(cause).__name__}: {cause}"))
        err.__cause__ = cause
        err.__suppress_context__ = True
        err.__context__ = None

    def _op(self) -> str | None:
        return self.call.info.operation_id

    # -- exceptions from the transport --
    def on_exception(self, exc: Exception) -> Step:
        if not isinstance(exc, httpx2.HTTPError):
            raise exc  # a bug or a cancellation-adjacent error is not a transport condition
        name = type(exc).__name__
        # not sent: the connection was never established
        not_sent = isinstance(exc, (httpx2.ConnectError, httpx2.ConnectTimeout, httpx2.PoolTimeout))
        if not not_sent and self.call.info.is_write:
            self.maybe_delivered = True
        if self._can_retry():
            return Retry(self._backoff(), name)
        if not_sent:
            msg = "cannot reach the Kaiwen Memory daemon (connection refused or not established)"
            if isinstance(exc, httpx2.PoolTimeout):
                err: KaiwenError = TransportError("no connection available in time", reason="pool_timeout", operation=self._op())
            else:
                err = DaemonUnavailable(msg, reason="unavailable", operation=self._op())
            self._chain(err, exc)
            return self._fail(err)
        reason = "timeout" if isinstance(exc, httpx2.TimeoutException) else "connection_lost"
        return Fail(self._unknown_or_transport(f"{reason} ({name})", reason, exc))

    def _unknown_or_transport(self, msg: str, reason: str, cause: BaseException | None, *, server_code: str | None = None, status: int | None = None) -> KaiwenError:
        if self.call.info.is_write:
            err: KaiwenError = UnknownOutcome(
                f"the outcome of this write is unknown: {msg}. Read the state before repeating it"
                + (f" or repeat it with idempotency_key={self.call.idempotency_key!r}" if self.call.idempotency_key else ""),
                reason=reason,
                idempotency_key=self.call.idempotency_key,
                server_code=server_code,
                status=status,
                operation=self._op(),
            )
        else:
            err = TransportError(msg, reason=reason, status=status, operation=self._op())
        if cause is not None:
            self._chain(err, cause)
        return err

    # -- responses --
    def on_response(self, status: int, headers: httpx2.Headers | dict[str, str], content: bytes) -> Step:
        if 200 <= status < 300:
            try:
                data = json.loads(content) if content else None
                value = self.call.parse(data) if self.call.parse else data
            except Exception as exc:  # malformed JSON or a body that does not fit the contract
                if self.call.info.is_write:
                    self.maybe_delivered = True
                if self._can_retry():
                    return Retry(self._backoff(), "malformed")
                return Fail(self._unknown_or_transport(f"malformed response ({type(exc).__name__})", "malformed_response", exc, status=status))
            return Done((status, value) if self.call.with_status else value)
        err = self.error_from_response(status, headers, content)
        unknown = self.call.info.is_write and self._outcome_unknown(status, err.code)
        if unknown:
            self.maybe_delivered = True
        retriable_status = status in (429, 503, 500, 504)
        if retriable_status and self._can_retry():
            ra = err.retry_after
            if ra is None:
                return Retry(self._backoff(), f"http {status}")
            if ra <= self.policy.max_retry_after:
                return Retry(ra, f"http {status}")
        if unknown:
            return Fail(self._unknown_or_transport(f"the daemon answered {status} {err.code or ''}".strip(), "server_" + str(status), err, server_code=err.code, status=status))
        return self._fail(err)

    @staticmethod
    def _outcome_unknown(status: int, code: str | None) -> bool:
        """A failure of a WRITE is definite only when the catalogue lists exactly this code with
        exactly this status and says its outcome is known. Anything else - an unknown code, a
        status that differs from the catalogue, a redirect (never followed), a body that is not an
        error object, any 5xx - leaves the outcome unknown."""
        entry = _catalogue.ERRORS.get(code or "")
        if entry is not None and entry[0] == status:
            return bool(entry[2])
        return True

    def error_from_response(self, status: int, headers: Any, content: bytes) -> KaiwenError:
        body: Any = None
        try:
            body = json.loads(content) if content else None
        except ValueError:
            body = None
        detail = body.get("error") if isinstance(body, dict) else None
        retry_after = parse_retry_after(headers.get("retry-after") if hasattr(headers, "get") else None)
        if isinstance(detail, dict) and isinstance(detail.get("code"), str):
            code = detail["code"]
            message = self._scrub(str(detail.get("message", "")))
            cls = error_class_for(code)
            return cls(
                message,
                code=code,
                status=status,
                field=self._scrub_any(detail.get("field")),
                items=self._scrub_any(detail.get("items")),
                expected_revision=detail.get("expected_revision"),
                current_revision=detail.get("current_revision"),
                retry_after=retry_after,
                operation=self._op(),
            )
        # not the documented error envelope (proxy, redirect, truncated body): keep the status only
        from .errors import DomainError

        return DomainError(f"unexpected HTTP {status} without an error object", code=f"HTTP_{status}", status=status, retry_after=retry_after, operation=self._op())

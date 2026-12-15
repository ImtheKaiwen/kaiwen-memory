"""Client configuration: base URL policy, credential handling, retry policy."""

from __future__ import annotations

import ipaddress
import re
import os
from dataclasses import dataclass
from urllib.parse import urlsplit

from .errors import ConfigurationError

SUPPORTED_API = "v1"


class Token:
    """A bearer credential that never reveals itself in ``repr``/``str``/logging."""

    __slots__ = ("_value",)

    def __init__(self, value: str) -> None:
        self._value = value

    def reveal(self) -> str:
        return self._value

    def __repr__(self) -> str:
        return "Token(<redacted>)"

    __str__ = __repr__

    def __reduce__(self):  # never pickle a credential by accident
        raise TypeError("a Token is not picklable")


@dataclass(frozen=True)
class RetryPolicy:
    """Bounded retries; applied only to operations the contract marks retryable."""

    max_attempts: int = 3
    base_delay: float = 0.2
    max_delay: float = 2.0
    max_retry_after: float = 30.0  # a longer Retry-After is surfaced instead of waited for

    def __post_init__(self) -> None:
        if not 1 <= self.max_attempts <= 10:
            raise ConfigurationError("max_attempts must be between 1 and 10")


def is_loopback_host(host: str) -> bool:
    """Literal loopback only: ``localhost``, 127.0.0.0/8 and ``::1``. No DNS resolution."""
    host = host.strip("[]").lower()
    if host == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def validate_base_url(base_url: str, *, allow_non_loopback: bool) -> str:
    try:
        parts = urlsplit(base_url)
        port = parts.port
        host = parts.hostname
    except ValueError as exc:
        raise ConfigurationError(f"invalid base_url: {exc}") from None
    if parts.scheme not in ("http", "https") or not host:
        raise ConfigurationError("base_url must be an http(s) URL with a host, e.g. http://127.0.0.1:47311")
    if port is None:
        raise ConfigurationError("base_url needs an explicit port, e.g. http://127.0.0.1:47311")
    if parts.username is not None or parts.password is not None:
        raise ConfigurationError("credentials in the base_url are not accepted; pass token= or token_file=")
    if parts.path not in ("", "/") or parts.query or parts.fragment:
        raise ConfigurationError("base_url must be an origin (scheme, host, port) without path, query or fragment")
    if not is_loopback_host(host) and not allow_non_loopback:
        raise ConfigurationError(
            "refusing a non-loopback base_url: the daemon API is local-only. "
            "Pass allow_non_loopback=True only if you understand the exposure (the token would cross the network)."
        )
    h = f"[{host}]" if ":" in host else host
    return f"{parts.scheme}://{h}:{port}"


_TOKEN_RE = re.compile(r"[\x21-\x7e]+")


def _valid(value: str, what: str) -> Token:
    if not _TOKEN_RE.fullmatch(value):
        raise ConfigurationError(f"{what} must be printable ASCII without spaces or line breaks")
    return Token(value)


def resolve_token(token: str | Token | None, token_file: str | os.PathLike[str] | None) -> Token | None:
    """The credential comes only from what the caller passes: a string or one explicit file."""
    if token is not None and token_file is not None:
        raise ConfigurationError("pass either token= or token_file=, not both")
    if isinstance(token, Token):
        return token
    if token is not None:
        if not isinstance(token, str):
            raise ConfigurationError("token must be a string")
        value = token.strip()
        if not value:
            raise ConfigurationError("token is empty")
        return _valid(value, "token")
    if token_file is not None:
        try:
            with open(token_file, encoding="utf-8") as fh:
                value = fh.read().strip()
        except OSError as exc:
            # name the file, never its content
            raise ConfigurationError(f"cannot read token_file {os.fspath(token_file)!r}: {type(exc).__name__}") from None
        if not value:
            raise ConfigurationError(f"token_file {os.fspath(token_file)!r} is empty")
        return _valid(value, "the token in token_file")
    return None

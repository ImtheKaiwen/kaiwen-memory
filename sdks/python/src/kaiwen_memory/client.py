"""The synchronous client."""

from __future__ import annotations

import os
from typing import Any

import httpx2

from . import resources as r
from ._config import RetryPolicy, Token, resolve_token, validate_base_url
from ._core import Call, info_for
from ._generated.api.system import me as _me
from ._generated.models import HealthDto, PrincipalDto
from ._transport import SyncTransport
from .errors import ConfigurationError


def resolve_base_url(base_url: str | None, port: int | None, allow_non_loopback: bool) -> str:
    if (base_url is None) == (port is None):
        raise ConfigurationError("give exactly one of base_url= (e.g. 'http://127.0.0.1:47311') or port=")
    if port is not None:
        if isinstance(port, bool) or not isinstance(port, int) or not 1 <= port <= 65535:
            raise ConfigurationError("port must be an integer between 1 and 65535")
        base_url = f"http://127.0.0.1:{port}"
    return validate_base_url(str(base_url), allow_non_loopback=allow_non_loopback)


class KaiwenMemory:
    """Synchronous client for a local Kaiwen Memory daemon.

    >>> with KaiwenMemory(port=47311, token_file="owner.token") as kw:   # doctest: +SKIP
    ...     ws = kw.workspaces.list().items[0]

    The client talks to loopback addresses only unless ``allow_non_loopback=True``. The token
    comes only from ``token=`` or ``token_file=``; nothing is discovered. It is never shown by
    ``repr`` or included in an error. Use one client per thread of control or share it: calls
    are independent; ``close()`` releases the connection pool.
    """

    def __init__(
        self,
        base_url: str | None = None,
        *,
        port: int | None = None,
        token: str | Token | None = None,
        token_file: str | os.PathLike[str] | None = None,
        token_provider: Any = None,
        allow_non_loopback: bool = False,
        timeout: float = 10.0,
        retry: RetryPolicy | None = None,
        verify_compatibility: bool = True,
        transport: httpx2.BaseTransport | None = None,
        _sleep: Any = None,
        _rng: Any = None,
    ) -> None:
        self._base_url = resolve_base_url(base_url, port, allow_non_loopback)
        if token_provider is not None:
            if token is not None or token_file is not None:
                raise ConfigurationError("pass only one of token=, token_file= and token_provider=")
            if not callable(token_provider):
                raise ConfigurationError("token_provider must be a callable returning the token")
        self._token = resolve_token(token, token_file)
        self._has_provider = token_provider is not None
        extra: dict[str, Any] = {}
        if token_provider is not None:
            extra["token_provider"] = token_provider
        if _sleep is not None:
            extra["sleep"] = _sleep
        if _rng is not None:
            extra["rng"] = _rng
        self._transport = SyncTransport(self._base_url, self._token, timeout=timeout, retry=retry, verify_compatibility=verify_compatibility, transport=transport, **extra)
        t = self._transport
        self.workspaces = r.Workspaces(t)
        self.projects = r.Projects(t)
        self.memories = r.Memories(t)
        self.search = r.Search(t)
        self.evidence = r.Evidence(t)
        self.relations = r.Relations(t)
        self.commits = r.Commits(t)
        self.sessions = r.Sessions(t)
        self.checkpoints = r.Checkpoints(t)
        self.context = r.Context(t)
        self.consent = r.Consent(t)
        self.operations = r.Operations(t)
        self.redactions = r.Redactions(t)
        self.admin = r.Admin(t)

    def __repr__(self) -> str:
        return f"{type(self).__name__}(base_url={self._base_url!r}, authenticated={self._token is not None or self._has_provider})"

    __str__ = __repr__

    def __enter__(self) -> KaiwenMemory:
        return self

    def __exit__(self, *exc: object) -> None:
        self.close()

    def close(self) -> None:
        """Release connections. Idempotent."""
        self._transport.close()

    def health(self) -> HealthDto:
        """Liveness (no credential needed). Raises ``CompatibilityError`` for an unsupported API version."""
        return self.check_compatibility()

    def check_compatibility(self) -> HealthDto:
        """Verify ``health.api_version`` equals the supported API (``v1``). The daemon does not
        expose its contract version over HTTP, so no minimum contract version can be checked."""
        return self._transport.check_compatibility()

    def me(self) -> PrincipalDto:
        """The calling principal."""
        return self._transport.run(Call(info_for("me"), _me._get_kwargs(), PrincipalDto.from_dict))

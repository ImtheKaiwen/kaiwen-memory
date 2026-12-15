"""The asyncio client."""

from __future__ import annotations

import os
from typing import Any

import httpx2

from . import aresources as r
from ._config import RetryPolicy, Token, resolve_token
from ._core import Call, info_for
from ._generated.api.system import me as _me
from ._generated.models import HealthDto, PrincipalDto
from ._transport import AsyncTransport
from .client import resolve_base_url
from .errors import ConfigurationError


class AsyncKaiwenMemory:
    """Asyncio client for a local Kaiwen Memory daemon (same rules as :class:`KaiwenMemory`).

    Use it as ``async with``, or call ``await client.close()``.

    **Cancellation is not rollback.** If a task awaiting a write is cancelled (or wrapped in
    ``asyncio.timeout``/``wait_for`` that expires) after the request was sent, the daemon may
    still apply it. The outcome is unknown; read the state, or repeat the call with the same
    ``idempotency_key`` for operations that accept one.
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
        transport: httpx2.AsyncBaseTransport | None = None,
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
        self._transport = AsyncTransport(self._base_url, self._token, timeout=timeout, retry=retry, verify_compatibility=verify_compatibility, transport=transport, **extra)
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

    async def __aenter__(self) -> AsyncKaiwenMemory:
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.close()

    async def close(self) -> None:
        await self._transport.close()

    async def health(self) -> HealthDto:
        return await self.check_compatibility()

    async def check_compatibility(self) -> HealthDto:
        return await self._transport.check_compatibility()

    async def me(self) -> PrincipalDto:
        return await self._transport.run(Call(info_for("me"), _me._get_kwargs(), PrincipalDto.from_dict))

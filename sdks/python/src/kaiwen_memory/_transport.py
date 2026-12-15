"""The one request path: sync and async transports over httpx2 sharing :mod:`._core`.

Everything the public clients send goes through ``run`` here (authentication, retry,
idempotency, error mapping). The conformance runner uses the same path via ``run_raw``.
"""

from __future__ import annotations

import asyncio
import logging
import random
import threading
import time
from collections.abc import AsyncIterator, Callable, Iterator
from typing import Any

import httpx2

from ._config import SUPPORTED_API, RetryPolicy, Token
from ._core import Call, CallState, Done, Fail, OpInfo, build_request, info_for, raw_info
from ._generated.api.system import health as _gen_health
from ._generated.models.health_dto import HealthDto
from ._version import __version__
from .errors import CompatibilityError, KaiwenError

log = logging.getLogger("kaiwen_memory")
USER_AGENT = f"kaiwen-memory-python/{__version__}"


def _health_call() -> Call:
    return Call(info_for("health"), _gen_health._get_kwargs(), HealthDto.from_dict)


def _check_api(h: HealthDto) -> None:
    if h.api_version != SUPPORTED_API:
        raise CompatibilityError(
            f"the daemon speaks API {h.api_version!r}; this SDK supports {SUPPORTED_API!r} only",
            code="API_VERSION_UNSUPPORTED",
        )


def _make_http(cls: type, base_url: str, timeout: float, transport: Any) -> Any:
    kw: dict[str, Any] = dict(
        base_url=base_url,
        timeout=httpx2.Timeout(timeout, connect=min(timeout, 5.0)),
        follow_redirects=False,  # the credential must never follow a redirect
        trust_env=False,  # no proxy/netrc/CA environment may intercept loopback traffic
    )
    if transport is not None:
        kw["transport"] = transport
    return cls(**kw)


class SyncTransport:
    def __init__(
        self,
        base_url: str,
        token: Token | None,
        *,
        timeout: float = 10.0,
        retry: RetryPolicy | None = None,
        verify_compatibility: bool = True,
        transport: httpx2.BaseTransport | None = None,
        sleep: Callable[[float], None] = time.sleep,
        rng: random.Random | None = None,
    ) -> None:
        self._token = token
        self._retry = retry or RetryPolicy()
        self._sleep = sleep
        self._rng = rng or random.Random()
        self._verify = verify_compatibility
        self._compat_ok = False
        self._lock = threading.Lock()
        self._http = _make_http(httpx2.Client, base_url, timeout, transport)

    def close(self) -> None:
        self._http.close()

    def _attempts(self, call: Call) -> Any:
        state = CallState(call, self._retry, self._token, self._rng)
        while True:
            state.begin()
            req = build_request(call, self._token, USER_AGENT)
            log.debug("request %s %s attempt=%d", req["method"], req["url"], state.attempt)
            try:
                resp = self._http.request(**req)
            except Exception as exc:
                step = state.on_exception(exc)
            else:
                log.debug("response %s attempt=%d", resp.status_code, state.attempt)
                step = state.on_response(resp.status_code, resp.headers, resp.content)
            if isinstance(step, Done):
                return step.value
            if isinstance(step, Fail):
                raise step.error
            log.debug("retrying after %.2fs (%s)", step.delay, step.why)
            self._sleep(step.delay)

    def _ensure_compatible(self) -> None:
        if not self._verify or self._compat_ok:
            return
        with self._lock:
            if not self._compat_ok:
                _check_api(self._attempts(_health_call()))
                self._compat_ok = True

    def run(self, call: Call) -> Any:
        if call.info.operation_id != "health":
            self._ensure_compatible()
        return self._attempts(call)

    def check_compatibility(self) -> HealthDto:
        h = self._attempts(_health_call())
        _check_api(h)
        self._compat_ok = True
        return h

    def paginate(self, fetch: Callable[[str | None, int], Any], *, max_items: int, page_size: int) -> Iterator[Any]:
        return _paginate(fetch, max_items, page_size)


class AsyncTransport:
    def __init__(
        self,
        base_url: str,
        token: Token | None,
        *,
        timeout: float = 10.0,
        retry: RetryPolicy | None = None,
        verify_compatibility: bool = True,
        transport: httpx2.AsyncBaseTransport | None = None,
        sleep: Callable[[float], Any] = asyncio.sleep,
        rng: random.Random | None = None,
    ) -> None:
        self._token = token
        self._retry = retry or RetryPolicy()
        self._sleep = sleep
        self._rng = rng or random.Random()
        self._verify = verify_compatibility
        self._compat_ok = False
        self._lock = asyncio.Lock()
        self._http = _make_http(httpx2.AsyncClient, base_url, timeout, transport)

    async def close(self) -> None:
        await self._http.aclose()

    async def _attempts(self, call: Call) -> Any:
        # Cancellation (asyncio.CancelledError) is a BaseException and is never caught here:
        # it propagates at once, and the request may already have been applied by the daemon.
        state = CallState(call, self._retry, self._token, self._rng)
        while True:
            state.begin()
            req = build_request(call, self._token, USER_AGENT)
            log.debug("request %s %s attempt=%d", req["method"], req["url"], state.attempt)
            try:
                resp = await self._http.request(**req)
            except Exception as exc:
                step = state.on_exception(exc)
            else:
                log.debug("response %s attempt=%d", resp.status_code, state.attempt)
                step = state.on_response(resp.status_code, resp.headers, resp.content)
            if isinstance(step, Done):
                return step.value
            if isinstance(step, Fail):
                raise step.error
            log.debug("retrying after %.2fs (%s)", step.delay, step.why)
            await self._sleep(step.delay)

    async def _ensure_compatible(self) -> None:
        if not self._verify or self._compat_ok:
            return
        async with self._lock:
            if not self._compat_ok:
                _check_api(await self._attempts(_health_call()))
                self._compat_ok = True

    async def run(self, call: Call) -> Any:
        if call.info.operation_id != "health":
            await self._ensure_compatible()
        return await self._attempts(call)

    async def check_compatibility(self) -> HealthDto:
        h = await self._attempts(_health_call())
        _check_api(h)
        self._compat_ok = True
        return h

    def paginate(self, fetch: Callable[[str | None, int], Any], *, max_items: int, page_size: int) -> AsyncIterator[Any]:
        return _apaginate(fetch, max_items, page_size)


def _bounds(max_items: int, page_size: int) -> None:
    if not isinstance(max_items, int) or isinstance(max_items, bool) or max_items < 1:
        raise ValueError("max_items must be a positive integer: unbounded iteration is not offered")
    if not 1 <= page_size <= 200:
        raise ValueError("page_size must be between 1 and 200")


def _next(page: Any, cursor: str | None) -> str | None:
    nxt = page.next_cursor if isinstance(page.next_cursor, str) else None
    if nxt is not None and nxt == cursor:
        raise KaiwenError("the daemon returned the same pagination cursor twice", code="PAGINATION_LOOP")
    return nxt


def _paginate(fetch: Callable[[str | None, int], Any], max_items: int, page_size: int) -> Iterator[Any]:
    _bounds(max_items, page_size)
    cursor: str | None = None
    remaining = max_items
    while remaining > 0:
        page = fetch(cursor, min(page_size, remaining))
        for item in page.items[:remaining]:
            remaining -= 1
            yield item
        cursor = _next(page, cursor)
        if cursor is None:
            return


async def _apaginate(fetch: Callable[[str | None, int], Any], max_items: int, page_size: int) -> AsyncIterator[Any]:
    _bounds(max_items, page_size)
    cursor: str | None = None
    remaining = max_items
    while remaining > 0:
        page = await fetch(cursor, min(page_size, remaining))
        for item in page.items[:remaining]:
            remaining -= 1
            yield item
        cursor = _next(page, cursor)
        if cursor is None:
            return


def raw_call(method: str, path: str, *, headers: dict[str, str] | None = None, json_body: Any = None, content: bytes | None = None, content_type: str | None = None, params: dict[str, Any] | None = None, idempotency_key: str | None = None) -> Call:
    """A call for a path the SDK has no resource method for (conformance runner, diagnostics).

    It uses the same authentication, error mapping and unknown-outcome rules as every other
    call but is never retried (no contract entry says it may be). A successful call returns
    ``(http_status, parsed_json)``.
    """
    kwargs: dict[str, Any] = {"method": method, "url": path, "headers": dict(headers or {})}
    if params:
        kwargs["params"] = params
    if json_body is not None:
        kwargs["json"] = json_body
    if content_type:
        kwargs["headers"]["Content-Type"] = content_type
    return Call(raw_info(method), kwargs, None, idempotency_key, content, with_status=True)

"""The one request path: sync and async transports over httpx2 sharing :mod:`._core`.

Everything the public clients send goes through ``run`` here (authentication, retry,
idempotency, error mapping). The conformance runner uses the same path via ``run_raw``.
"""

from __future__ import annotations

import asyncio
import inspect
import logging
import random
import re
import threading
import time
from collections.abc import AsyncIterator, Callable, Iterator
from typing import Any

import httpx2

from ._config import SUPPORTED_API, RetryPolicy, Token
from ._core import PAGE_SCOPE, Call, CallState, CredentialScope, Done, Fail, OpInfo, ProviderFailure, build_request, info_for, raw_info
from ._generated.api.system import health as _gen_health
from ._generated.models.health_dto import HealthDto
from ._version import __version__
from .errors import CompatibilityError, KaiwenError

__all__ = ["SyncTransport", "AsyncTransport"]  # raw_call is private/test-only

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


_TOKEN_SHAPE = re.compile(r"[\x21-\x7e]+")


def _as_token(value: Any) -> Token:
    if not isinstance(value, str) or not _TOKEN_SHAPE.fullmatch(value):
        raise ProviderFailure("the provider did not return a printable ASCII token")
    return Token(value)


def _sync_provider(provider: Callable[[], str], timeout: float) -> Token:
    """Run the provider in a helper thread so that a hanging provider is bounded by ``timeout``."""
    box: list[Any] = []

    def run() -> None:
        try:
            box.append(("ok", provider()))
        except BaseException as exc:  # noqa: BLE001 - reported by type only: the exception may hold the credential
            box.append(("err", type(exc).__name__))

    th = threading.Thread(target=run, name="kaiwen-token-provider", daemon=True)
    th.start()
    th.join(timeout)
    if th.is_alive():
        raise ProviderFailure(f"the token provider did not answer within {timeout:g} s")
    kind, value = box[0]
    if kind == "err":
        raise ProviderFailure(f"the token provider raised {value}")
    return _as_token(value)


class _ProviderRaised(Exception):
    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.name = name


def _in_daemon_thread(fn: Callable[[], Any]) -> asyncio.Future[Any]:
    """Run a synchronous provider in its own DAEMON thread and bridge the answer to the running loop. (``asyncio.to_thread``
    would use the loop's non-daemon executor, and a hung provider would then block ``asyncio.run`` from returning.)"""
    loop = asyncio.get_running_loop()
    fut: asyncio.Future[Any] = loop.create_future()

    def deliver(ok: bool, value: Any) -> None:
        if not fut.done():  # not cancelled by the deadline
            fut.set_result((ok, value))

    def run() -> None:
        try:
            outcome = (True, fn())
        except BaseException as exc:  # noqa: BLE001 - by type only: the exception may hold the credential
            outcome = (False, type(exc).__name__)
        try:
            loop.call_soon_threadsafe(deliver, *outcome)
        except RuntimeError:
            pass  # the loop is already closed: nobody is waiting

    threading.Thread(target=run, name="kaiwen-token-provider", daemon=True).start()
    return fut


async def _async_provider(provider: Callable[[], Any], timeout: float) -> Token:
    async def run() -> Any:
        if inspect.iscoroutinefunction(provider):
            value = await provider()
        else:
            ok, value = await _in_daemon_thread(provider)
            if not ok:
                raise _ProviderRaised(value)
        return (await value) if inspect.isawaitable(value) else value

    failure: str | None = None
    value: Any = None
    try:
        value = await asyncio.wait_for(run(), timeout)
    except TimeoutError:
        failure = f"the token provider did not answer within {timeout:g} s"
    except _ProviderRaised as pr:
        failure = f"the token provider raised {pr.name}"
    except Exception as exc:  # reported by type only: the exception may hold the credential
        failure = f"the token provider raised {type(exc).__name__}"
    if failure is not None:  # raised outside the handler: no __context__ keeps the provider's exception
        raise ProviderFailure(failure)
    return _as_token(value)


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
        token_provider: Callable[[], str] | None = None,
    ) -> None:
        self._token = token
        self._provider = token_provider
        self._timeout = timeout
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
        state = CallState(call, self._retry, self._token, self._rng, scope=PAGE_SCOPE.get())
        try:
            return self._attempts_inner(call, state)
        except (KeyboardInterrupt, asyncio.CancelledError) as e:
            state.on_cancel(e)
            _note_key(e, call)
            raise

    def _attempts_inner(self, call: Call, state: CallState) -> Any:
        while True:
            state.begin()
            token: Token | None = None
            failed: KaiwenError | None = None
            try:
                token = _sync_provider(self._provider, self._timeout) if self._provider is not None else self._token
            except ProviderFailure as pf:
                failed = state.credential_failed(pf.why).error
            if failed is not None:
                raise failed
            stop = state.credential(token)
            if stop is not None:
                raise stop.error
            req = build_request(call, token, USER_AGENT)
            log.debug("request %s %s attempt=%d", req["method"], req["url"], state.attempt)
            state.in_flight = True
            try:
                resp = self._http.request(**req)
            except Exception as exc:
                state.in_flight = False
                step = state.on_exception(exc)
            else:
                state.in_flight = False
                log.debug("response %s attempt=%d", resp.status_code, state.attempt)
                step = state.on_response(resp.status_code, resp.headers, resp.content)
            finally:
                req = {}  # the request holds the Authorization header: do not leave it in the frame of a raised error
            if isinstance(step, Done):
                return step.value
            if isinstance(step, Fail):
                raise step.error
            log.debug("retrying after %.2fs (%s)", step.delay, step.why)
            failed = None
            try:
                self._sleep(step.delay)
            except Exception as exc:
                failed = state.on_backoff_failure(exc)
            if failed is not None:
                raise failed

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

    def paginate(self, fetch: Callable[[str | None, int], Any], *, max_items: int, page_size: int, max_pages: int | None = None) -> Iterator[Any]:
        return _paginate(fetch, max_items, page_size, max_pages)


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
        token_provider: Callable[[], Any] | None = None,
    ) -> None:
        self._token = token
        self._provider = token_provider
        self._timeout = timeout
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
        state = CallState(call, self._retry, self._token, self._rng, scope=PAGE_SCOPE.get())
        try:
            return await self._attempts_inner(call, state)
        except (KeyboardInterrupt, asyncio.CancelledError) as e:
            state.on_cancel(e)
            _note_key(e, call)
            raise

    async def _attempts_inner(self, call: Call, state: CallState) -> Any:
        # Cancellation (asyncio.CancelledError) is a BaseException and is never caught here:
        # it propagates at once, and the request may already have been applied by the daemon.
        while True:
            state.begin()
            token: Token | None = None
            failed: KaiwenError | None = None
            try:
                token = await _async_provider(self._provider, self._timeout) if self._provider is not None else self._token
            except ProviderFailure as pf:
                failed = state.credential_failed(pf.why).error
            if failed is not None:
                raise failed
            stop = state.credential(token)
            if stop is not None:
                raise stop.error
            req = build_request(call, token, USER_AGENT)
            log.debug("request %s %s attempt=%d", req["method"], req["url"], state.attempt)
            state.in_flight = True
            try:
                resp = await self._http.request(**req)
            except Exception as exc:
                state.in_flight = False
                step = state.on_exception(exc)
            else:
                state.in_flight = False
                log.debug("response %s attempt=%d", resp.status_code, state.attempt)
                step = state.on_response(resp.status_code, resp.headers, resp.content)
            finally:
                req = {}  # the request holds the Authorization header: do not leave it in the frame of a raised error
            if isinstance(step, Done):
                return step.value
            if isinstance(step, Fail):
                raise step.error
            log.debug("retrying after %.2fs (%s)", step.delay, step.why)
            failed = None
            try:
                await self._sleep(step.delay)
            except Exception as exc:
                failed = state.on_backoff_failure(exc)
            if failed is not None:
                raise failed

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

    def paginate(self, fetch: Callable[[str | None, int], Any], *, max_items: int, page_size: int, max_pages: int | None = None) -> AsyncIterator[Any]:
        return _apaginate(fetch, max_items, page_size, max_pages)


def _note_key(exc: BaseException, call: Call) -> None:
    """A cancelled/interrupted write has an unknown outcome: record its idempotency key on the
    exception (``exc.__notes__``) so the caller can resolve it by replaying with the same key."""
    if call.info.is_write and call.idempotency_key:
        exc.add_note(f"kaiwen-memory: the outcome of this write is unknown; replay with idempotency_key={call.idempotency_key!r}")


def _bounds(max_items: int, page_size: int, max_pages: int | None) -> int:
    if not isinstance(max_items, int) or isinstance(max_items, bool) or max_items < 1:
        raise ValueError("max_items must be a positive integer: unbounded iteration is not offered")
    if not 1 <= page_size <= 200:
        raise ValueError("page_size must be between 1 and 200")
    if max_pages is None:
        max_pages = max_items + 1  # every page but the last must carry at least one item
    if not isinstance(max_pages, int) or isinstance(max_pages, bool) or max_pages < 1:
        raise ValueError("max_pages must be a positive integer")
    return max_pages


def _loop(why: str) -> KaiwenError:
    return KaiwenError(f"pagination stopped: {why}", code="PAGINATION_LOOP")


def _advance(page: Any, cursor: str | None, seen: set[str], pages: int, max_pages: int) -> str | None:
    nxt = page.next_cursor if isinstance(page.next_cursor, str) else None  # null/absent = last page
    if nxt is None:
        return None
    if nxt == cursor or nxt in seen:
        raise _loop("the daemon returned a cursor it had already returned")
    if pages >= max_pages:
        raise _loop(f"more than max_pages={max_pages} pages without reaching max_items (empty or repeating pages)")
    seen.add(nxt)
    return nxt


def _paginate(fetch: Callable[[str | None, int], Any], max_items: int, page_size: int, max_pages: int | None) -> Iterator[Any]:
    max_pages = _bounds(max_items, page_size, max_pages)
    cursor: str | None = None
    seen: set[str] = set()
    remaining, pages = max_items, 0
    scope = CredentialScope()  # one principal for the whole walk
    while remaining > 0:
        marker = PAGE_SCOPE.set(scope)
        try:
            page = fetch(cursor, min(page_size, remaining))
        finally:
            PAGE_SCOPE.reset(marker)
        pages += 1
        for item in page.items[:remaining]:
            remaining -= 1
            yield item
        cursor = _advance(page, cursor, seen, pages, max_pages)
        if cursor is None:
            return


async def _apaginate(fetch: Callable[[str | None, int], Any], max_items: int, page_size: int, max_pages: int | None) -> AsyncIterator[Any]:
    max_pages = _bounds(max_items, page_size, max_pages)
    cursor: str | None = None
    seen: set[str] = set()
    remaining, pages = max_items, 0
    scope = CredentialScope()  # one principal for the whole walk
    while remaining > 0:
        marker = PAGE_SCOPE.set(scope)
        try:
            page = await fetch(cursor, min(page_size, remaining))
        finally:
            PAGE_SCOPE.reset(marker)
        pages += 1
        for item in page.items[:remaining]:
            remaining -= 1
            yield item
        cursor = _advance(page, cursor, seen, pages, max_pages)
        if cursor is None:
            return


def raw_call(method: str, path: str, *, headers: dict[str, str] | None = None, json_body: Any = None, content: bytes | None = None, content_type: str | None = None, params: dict[str, Any] | None = None, idempotency_key: str | None = None) -> Call:
    """PRIVATE / TEST-ONLY (not public API, not in ``__all__``): a call for a path the SDK has no
    resource method for (conformance runner, diagnostics).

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

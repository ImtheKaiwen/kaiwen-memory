"""Regression tests for the second review (credential chaining, pagination bounds, keys, scrubbing)."""

import asyncio
import json

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import _transport
from kaiwen_memory._config import resolve_token

from helpers import MEMORY, TOKEN, Recorder, async_client, err, json_response, sync_client


def chain(exc):
    seen, stack = [], [exc]
    while stack:
        e = stack.pop()
        if e is None or any(e is s for s in seen):
            continue
        seen.append(e)
        stack += [e.__cause__, e.__context__]
    return seen


def assert_no_token(exc):
    for e in chain(exc):
        text = repr(e) + str(e) + repr(vars(e)) + repr(e.args) + "".join(getattr(e, "__notes__", []))
        assert TOKEN not in text, type(e)
        assert not hasattr(getattr(e, "request", None), "headers") or TOKEN not in str(getattr(e, "request").headers), type(e)


# 1. no object holding the request/Authorization header is ever chained
@pytest.mark.mock
@pytest.mark.parametrize("exc", [httpx2.ConnectError("refused"), httpx2.ReadError("reset"), httpx2.ReadTimeout("slow"), httpx2.WriteError("pipe")])
@pytest.mark.parametrize("op", ["read", "idempotent_write", "never_write"])
def test_exception_chain_never_references_the_request(exc, op):
    def boom(request):
        raise type(exc)(f"{exc} for {request.headers['authorization']}", request=request)  # hostile: message and .request carry the token

    with sync_client(boom) as c:
        with pytest.raises(kwm.KaiwenError) as ei:
            {"read": lambda: c.workspaces.list(), "idempotent_write": lambda: c.memories.create("w", "t"), "never_write": lambda: c.sessions.create("w", client_type="t")}[op]()
    assert ei.value.__cause__ is not None
    assert not any(isinstance(e, httpx2.HTTPError) for e in chain(ei.value))
    assert_no_token(ei.value)


@pytest.mark.mock
@pytest.mark.anyio
async def test_exception_chain_async():
    def boom(request):
        raise httpx2.ReadError(f"x {request.headers['authorization']}", request=request)

    async with async_client(boom) as c:
        with pytest.raises(kwm.UnknownOutcome) as ei:
            await c.sessions.create("w", client_type="t")
    assert not any(isinstance(e, httpx2.HTTPError) for e in chain(ei.value))
    assert_no_token(ei.value)


# 2. pagination: repeated cursors AND a page cap
def page(items, cursor):
    return json_response(200, {"items": [MEMORY | {"id": f"m{i}"} for i in items], "next_cursor": cursor})


@pytest.mark.mock
def test_pagination_repeated_cursor_detected_even_if_not_consecutive():
    rec = Recorder(page([1], "a"), page([2], "b"), page([3], "a"))
    with sync_client(rec) as c, pytest.raises(kwm.KaiwenError) as ei:
        list(c.memories.iter_memories("w", max_items=100, page_size=1))
    assert ei.value.code == "PAGINATION_LOOP" and len(rec.requests) == 3


@pytest.mark.mock
def test_pagination_empty_pages_with_fresh_cursors_stop_at_max_pages():
    n = iter(range(1000))
    rec = Recorder(lambda: page([], f"fresh-{next(n)}"))
    with sync_client(rec) as c, pytest.raises(kwm.KaiwenError) as ei:
        list(c.memories.iter_memories("w", max_items=3, page_size=1))
    assert ei.value.code == "PAGINATION_LOOP" and len(rec.requests) == 4  # default cap max_items + 1
    n2 = iter(range(1000))
    rec = Recorder(lambda: page([], f"x-{next(n2)}"))
    with sync_client(rec) as c, pytest.raises(kwm.KaiwenError):
        list(c.memories.iter_memories("w", max_items=1000, page_size=1, max_pages=5))
    assert len(rec.requests) == 5
    with sync_client(Recorder(page([], None))) as c:
        assert list(c.memories.iter_memories("w", max_items=5)) == []
    with pytest.raises(ValueError):
        list(sync_client(Recorder(page([], None))).memories.iter_memories("w", max_items=5, max_pages=0))


@pytest.mark.mock
@pytest.mark.anyio
async def test_pagination_async_loop_and_cap():
    async with async_client(Recorder(page([1], "a"), page([2], "b"), page([3], "a"))) as c:
        with pytest.raises(kwm.KaiwenError) as ei:
            [m async for m in c.memories.iter_memories("w", max_items=100, page_size=1)]
    assert ei.value.code == "PAGINATION_LOOP"
    n = iter(range(100))
    rec = Recorder(lambda: page([], f"f{next(n)}"))
    async with async_client(rec) as c:
        with pytest.raises(kwm.KaiwenError):
            [m async for m in c.search.iter_results("w", "q", max_items=2, page_size=1)]


# 3. the key of an unknown/cancelled write is recoverable
@pytest.mark.mock
@pytest.mark.anyio
async def test_cancelled_write_records_its_idempotency_key():
    started = asyncio.Event()

    async def handler(request):
        started.set()
        await asyncio.sleep(3600)

    async with async_client(handler) as c:
        t = asyncio.ensure_future(c.memories.create("w", "t", "c"))  # auto-generated key
        await started.wait()
        t.cancel()
        with pytest.raises(asyncio.CancelledError) as ei:
            await t
    notes = "".join(ei.value.__notes__)
    assert "unknown" in notes and "kwpy-" in notes
    async with async_client(handler) as c:  # a caller-chosen key is simply not generated
        started.clear()
        t = asyncio.ensure_future(c.memories.create("w", "t", "c", idempotency_key="mine-1"))
        await started.wait()
        t.cancel()
        with pytest.raises(asyncio.CancelledError) as ei:
            await t
    assert "mine-1" in "".join(ei.value.__notes__)


@pytest.mark.mock
def test_unknown_outcome_exposes_generated_key():
    with sync_client(Recorder(httpx2.ReadError("x"))) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        c.memories.create("w", "t")
    assert ei.value.idempotency_key.startswith("kwpy-")


# 4. any non-catalogued failure of a write is unknown
@pytest.mark.mock
@pytest.mark.parametrize("resp", [lambda: httpx2.Response(307, headers={"location": "http://x"}), lambda: httpx2.Response(302), lambda: json_response(418, err("TEAPOT")),
                                  lambda: json_response(404, err("NOT_A_CODE")), lambda: json_response(403, err("FORBIDDEN") | {}) if False else json_response(404, err("FORBIDDEN")),
                                  lambda: httpx2.Response(400, content=b"proxy says no")])
def test_non_catalogued_failure_of_a_write_is_unknown(resp):
    with sync_client(Recorder(resp)) as c, pytest.raises(kwm.UnknownOutcome):
        c.sessions.create("w", client_type="t")


@pytest.mark.mock
def test_catalogued_failures_of_a_write_stay_definite_and_reads_stay_mapped():
    with sync_client(Recorder(lambda: json_response(403, err("FORBIDDEN")))) as c, pytest.raises(kwm.Forbidden):
        c.sessions.create("w", client_type="t")
    with sync_client(Recorder(lambda: json_response(403, err("CONSENT_NOT_CURRENT")))) as c, pytest.raises(kwm.DomainError) as ei:
        c.sessions.create("w", client_type="t")
    assert type(ei.value) is kwm.DomainError
    with sync_client(Recorder(lambda: httpx2.Response(307))) as c, pytest.raises(kwm.TransportError) as te:
        c.workspaces.list()  # a read: not unknown, and not the documented error object
    assert not isinstance(te.value, kwm.UnknownOutcome) and te.value.status == 307


# 5. scrubbing of field and items
@pytest.mark.mock
def test_token_scrubbed_from_field_and_items():
    def handler(request):
        t = request.headers["authorization"].removeprefix("Bearer ")
        return json_response(400, err("INVALID_ARGUMENT", f"m {t}", field=f"f-{t}", items=[{"a": t, "b": [t]}, t]))

    with sync_client(handler) as c, pytest.raises(kwm.InvalidArgument) as ei:
        c.workspaces.list()
    e = ei.value
    assert TOKEN not in json.dumps([e.message, e.field, e.items]) and "[credential]" in e.field
    assert_no_token(e)


# 6. token syntax
@pytest.mark.parametrize("bad", ["a b", "abc\ndef", "tok\tx", "tök", "a\x00b", "ab\x7f", 5])
def test_token_must_be_printable_ascii(bad, tmp_path):
    with pytest.raises(kwm.ConfigurationError):
        resolve_token(bad, None)
    if isinstance(bad, str) and bad.strip() == bad:
        f = tmp_path / "t"
        f.write_bytes(bad.encode("utf-8"))
        with pytest.raises(kwm.ConfigurationError):
            resolve_token(None, f)
    assert resolve_token("kwn_abc.DEF-123", None).reveal() == "kwn_abc.DEF-123"


# 7. private raw path
def test_raw_call_is_private():
    assert "raw_call" not in _transport.__all__ and "raw_call" not in kwm.__all__
    assert "PRIVATE" in _transport.raw_call.__doc__

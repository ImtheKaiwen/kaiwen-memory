"""MOCK tests: httpx2.MockTransport simulates the server and the network. They prove the SDK's
reaction to failures; they do not prove what the real daemon does (see the daemon tests)."""

import asyncio
import json

import httpx2
import pytest

import kaiwen_memory as kwm

from helpers import MEMORY, SESSION, TOKEN, WRITE_OK, Recorder, async_client, err, json_response, sync_client

pytestmark = pytest.mark.mock

QUEUE_FULL = lambda: json_response(503, err("QUEUE_FULL", "busy"))  # noqa: E731
TIMEOUT_504 = lambda: json_response(504, err("TIMEOUT", "deadline"))  # noqa: E731


def create(c, **kw):
    return c.memories.create("ws_1", "t", "c", **kw)


# ---- 429 / 503 -------------------------------------------------------------------------------------

def test_429_honours_retry_after_then_succeeds_with_same_key():
    sleeps = []
    rec = Recorder(json_response(429, err("RATE_LIMITED"), {"Retry-After": "2"}), json_response(201, WRITE_OK))
    with sync_client(rec, sleeps=sleeps) as c:
        assert create(c).memory.id == "mem_1"
    assert sleeps == [2.0]
    assert len(rec.requests) == 2 and rec.keys[0] and rec.keys[0] == rec.keys[1]


def test_503_queue_full_is_retried_then_surfaced_not_unknown():
    sleeps = []
    rec = Recorder(QUEUE_FULL)
    with sync_client(rec, sleeps=sleeps) as c, pytest.raises(kwm.QueueFull) as ei:
        create(c)
    assert len(rec.requests) == 3 and len(sleeps) == 2  # bounded
    assert len(set(rec.keys)) == 1  # same key on every attempt
    assert not isinstance(ei.value, kwm.UnknownOutcome)


def test_429_retry_after_too_long_is_surfaced_not_slept():
    sleeps = []
    rec = Recorder(json_response(429, err("RATE_LIMITED"), {"Retry-After": "3600"}))
    with sync_client(rec, sleeps=sleeps) as c, pytest.raises(kwm.RateLimited) as ei:
        c.workspaces.list()
    assert sleeps == [] and len(rec.requests) == 1 and ei.value.retry_after == 3600.0


def test_never_ops_are_not_retried_on_429_or_503():
    for resp in (QUEUE_FULL, lambda: json_response(429, err("RATE_LIMITED"))):
        rec = Recorder(resp)
        with sync_client(rec) as c, pytest.raises(kwm.KaiwenError):
            c.sessions.create("ws_1", client_type="t")  # retry: never
        assert len(rec.requests) == 1


# ---- 504 / 500 -------------------------------------------------------------------------------------

def test_504_on_idempotent_write_retries_same_key_then_unknown_outcome():
    rec = Recorder(TIMEOUT_504)
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        create(c)
    assert len(rec.requests) == 3 and len(set(rec.keys)) == 1 and rec.keys[0]
    assert ei.value.idempotency_key == rec.keys[0] and ei.value.server_code == "TIMEOUT"
    assert "idempotency_key" in str(ei.value)


def test_504_on_idempotent_write_recovers_on_retry():
    rec = Recorder(TIMEOUT_504, json_response(200, {**WRITE_OK, "replayed": True}))
    with sync_client(rec) as c:
        assert create(c).replayed is True


def test_504_and_500_on_never_write_is_unknown_immediately():
    for resp in (TIMEOUT_504, lambda: json_response(500, err("INTERNAL", "boom"))):
        rec = Recorder(resp)
        with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
            c.sessions.create("ws_1", client_type="t")
        assert len(rec.requests) == 1 and ei.value.idempotency_key is None


def test_5xx_on_read_is_retried_and_surfaces_mapped_error_not_unknown():
    rec = Recorder(json_response(500, err("INTERNAL", "boom")))
    with sync_client(rec) as c, pytest.raises(kwm.Internal):
        c.workspaces.list()
    assert len(rec.requests) == 3


# ---- connection level ------------------------------------------------------------------------------

def test_connection_error_before_send_on_read_is_retried_then_daemon_unavailable():
    rec = Recorder(httpx2.ConnectError("refused"))
    with sync_client(rec) as c, pytest.raises(kwm.DaemonUnavailable) as ei:
        c.workspaces.list()
    assert len(rec.requests) == 3 and not isinstance(ei.value, kwm.NotFound)


def test_connection_error_before_send_recovers_for_idempotent_write_with_same_key():
    rec = Recorder(httpx2.ConnectError("refused"), json_response(201, WRITE_OK))
    with sync_client(rec) as c:
        assert create(c).memory.id == "mem_1"
    assert rec.keys[0] == rec.keys[1] is not None


def test_connection_error_on_never_write_is_not_retried():
    rec = Recorder(httpx2.ConnectError("refused"))
    with sync_client(rec) as c, pytest.raises(kwm.DaemonUnavailable):
        c.sessions.create("ws_1", client_type="t")
    assert len(rec.requests) == 1


@pytest.mark.parametrize("exc", [httpx2.ReadError("reset"), httpx2.RemoteProtocolError("eof"), httpx2.ReadTimeout("slow"), httpx2.WriteError("pipe")])
def test_connection_lost_after_send_on_never_write_is_unknown_outcome(exc):
    rec = Recorder(exc)
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        c.sessions.create("ws_1", client_type="t")
    assert len(rec.requests) == 1  # never repeated automatically
    assert type(exc).__name__ in str(ei.value.__cause__) and ei.value.__cause__ is not exc  # sanitized, never the live exception


def test_connection_reset_after_send_on_idempotent_write_retried_with_same_key_then_unknown():
    rec = Recorder(httpx2.ReadError("reset"))
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        create(c)
    assert len(rec.requests) == 3 and len(set(rec.keys)) == 1
    assert ei.value.idempotency_key == rec.keys[0]


def test_timeout_on_read_is_transport_error_not_unknown_outcome():
    rec = Recorder(httpx2.ReadTimeout("slow"))
    with sync_client(rec) as c, pytest.raises(kwm.TransportError) as ei:
        c.memories.get("ws_1", "mem_1")
    assert type(ei.value) is kwm.TransportError and ei.value.reason == "timeout"


def test_malformed_success_body_on_write_is_unknown_outcome():
    rec = Recorder(httpx2.Response(201, content=b"<html>proxy page</html>"))
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        c.sessions.create("ws_1", client_type="t")
    assert ei.value.reason == "malformed_response"
    rec = Recorder(json_response(201, {"id": "ses_1"}))  # valid JSON, missing required contract fields
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome):
        c.sessions.create("ws_1", client_type="t")


def test_successful_session_parse():
    with sync_client(Recorder(json_response(201, SESSION))) as c:
        assert c.sessions.create("ws_1", client_type="t").id == "ses_1"


# ---- never retried, whatever -----------------------------------------------------------------------

@pytest.mark.parametrize("status,code,cls", [(409, "CONFLICT", kwm.Conflict), (403, "FORBIDDEN", kwm.Forbidden), (400, "INVALID_ARGUMENT", kwm.InvalidArgument),
                                             (401, "UNAUTHENTICATED", kwm.Unauthenticated), (422, "IDEMPOTENCY_MISMATCH", kwm.IdempotencyMismatch), (404, "NOT_FOUND", kwm.NotFound)])
def test_definite_errors_are_never_retried(status, code, cls):
    rec = Recorder(json_response(status, err(code)))
    with sync_client(rec) as c, pytest.raises(cls):
        create(c)
    assert len(rec.requests) == 1


def test_conflict_never_triggers_fetch_and_overwrite():
    rec = Recorder(json_response(409, err("CONFLICT", "stale", expected_revision=1, current_revision=3)))
    with sync_client(rec) as c, pytest.raises(kwm.Conflict) as ei:
        c.memories.update("ws_1", "mem_1", expected_revision=1, title="x")
    assert (ei.value.expected_revision, ei.value.current_revision) == (1, 3)
    assert [r.method for r in rec.requests] == ["PATCH"]  # no GET, no second PATCH


def test_caller_supplied_key_is_used_on_every_attempt_and_request_is_idempotent_shaped():
    rec = Recorder(QUEUE_FULL, json_response(201, WRITE_OK))
    with sync_client(rec) as c:
        create(c, idempotency_key="my-key.1")
    assert rec.keys == ["my-key.1", "my-key.1"]
    body = json.loads(rec.requests[0].content)
    assert body == {"title": "t", "content": "c"} and rec.requests[0].headers["authorization"] == f"Bearer {TOKEN}"


def test_non_idempotent_calls_send_no_key():
    rec = Recorder(json_response(201, SESSION))
    with sync_client(rec) as c:
        c.sessions.create("ws_1", client_type="t")
    assert rec.keys == [None]


# ---- async -----------------------------------------------------------------------------------------

@pytest.mark.anyio
async def test_async_429_retry_after_and_same_key():
    sleeps = []
    rec = Recorder(json_response(429, err("RATE_LIMITED"), {"Retry-After": "1"}), json_response(201, WRITE_OK))
    async with async_client(rec, sleeps=sleeps) as c:
        assert (await create_async(c)).memory.id == "mem_1"
    assert sleeps == [1.0] and rec.keys[0] == rec.keys[1] is not None


async def create_async(c, **kw):
    return await c.memories.create("ws_1", "t", "c", **kw)


@pytest.mark.anyio
async def test_async_unknown_outcome_and_unavailable():
    async with async_client(Recorder(httpx2.ReadError("reset"))) as c:
        with pytest.raises(kwm.UnknownOutcome):
            await c.sessions.create("ws_1", client_type="t")
    async with async_client(Recorder(httpx2.ConnectError("refused"))) as c:
        with pytest.raises(kwm.DaemonUnavailable):
            await c.workspaces.list()


@pytest.mark.anyio
async def test_async_cancellation_propagates_and_is_not_rollback():
    """MOCK: the request reached the 'server' (it recorded it), then the caller cancelled.
    The SDK must not swallow or convert the cancellation, and the request is not undone."""
    applied = []
    started = asyncio.Event()

    async def handler(request):
        applied.append(request)  # the write is applied...
        started.set()
        await asyncio.sleep(3600)  # ...but the response never arrives
        return json_response(201, WRITE_OK)

    async with async_client(handler) as c:
        task = asyncio.ensure_future(c.memories.create("ws_1", "t", "c", idempotency_key="cancel-1"))
        await started.wait()
        task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await task
    assert len(applied) == 1 and applied[0].headers["idempotency-key"] == "cancel-1"


@pytest.mark.anyio
async def test_async_wait_for_timeout_is_cancellation_not_a_sdk_error():
    async def handler(request):
        await asyncio.sleep(3600)

    async with async_client(handler) as c:
        with pytest.raises(asyncio.TimeoutError):
            await asyncio.wait_for(c.workspaces.list(), 0.05)


@pytest.mark.anyio
async def test_async_compat_check_once_under_concurrency():
    rec = Recorder(json_response(200, {"api_version": "v1", "schema_version": 20, "status": "ok", "version": "0.1.0"}), json_response(200, {"items": []}))

    async def handler(request):
        return rec(request)

    async with async_client(handler, verify_compatibility=True) as c:
        await asyncio.gather(*(c.workspaces.list() for _ in range(5)))
    assert [r.url.path for r in rec.requests].count("/v1/health") == 1

"""MOCK tests for defect classes found in the TypeScript SDK review (coordinator note):
unknown outcome must be sticky, DaemonUnavailable only when nothing could have been delivered,
unexpected 5xx on writes are unknown, the operation-contract key rule, path parameter safety,
and `next_cursor: null` ends pagination. Sync and async."""

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory._transport import raw_call

from helpers import MEMORY, WRITE_OK, Recorder, async_client, err, json_response, sync_client

pytestmark = pytest.mark.mock

QF = lambda: json_response(503, err("QUEUE_FULL", "busy"))  # noqa: E731
RL = lambda: json_response(429, err("RATE_LIMITED"), {"Retry-After": "0"})  # noqa: E731
CONFLICT = lambda: json_response(409, err("CONFLICT", "x", expected_revision=1, current_revision=2))  # noqa: E731


def create(c):
    return c.memories.create("ws_1", "t", "c")


async def acreate(c):
    return await c.memories.create("ws_1", "t", "c")


# 1. unknown outcome is sticky: a later definite-looking failure of the same logical call stays unknown
STICKY = {
    "reset_then_503": [httpx2.ReadError("reset"), QF, QF],
    "reset_then_429": [httpx2.ReadError("reset"), RL, RL],
    "reset_then_refused": [httpx2.ReadError("reset"), httpx2.ConnectError("refused"), httpx2.ConnectError("refused")],
    "timeout_then_409": [httpx2.ReadTimeout("slow"), CONFLICT],
    "504_then_503": [lambda: json_response(504, err("TIMEOUT")), QF, QF],
    "malformed_then_503": [lambda: httpx2.Response(200, content=b"<html>"), QF, QF],
    "reset_then_400": [httpx2.ReadError("reset"), lambda: json_response(400, err("INVALID_ARGUMENT"))],
}


@pytest.mark.parametrize("name", STICKY)
def test_sticky_unknown_outcome_sync(name):
    rec = Recorder(*STICKY[name])
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as ei:
        create(c)
    e = ei.value
    assert not isinstance(e, (kwm.QueueFull, kwm.RateLimited, kwm.DaemonUnavailable, kwm.Conflict))
    assert e.__cause__ is not None and e.idempotency_key and e.idempotency_key.startswith("kwpy-")
    assert len(set(rec.keys)) == 1


@pytest.mark.anyio
@pytest.mark.parametrize("name", STICKY)
async def test_sticky_unknown_outcome_async(name):
    rec = Recorder(*STICKY[name])
    async with async_client(rec) as c:
        with pytest.raises(kwm.UnknownOutcome) as ei:
            await acreate(c)
    assert not isinstance(ei.value, (kwm.QueueFull, kwm.RateLimited, kwm.DaemonUnavailable)) and ei.value.__cause__ is not None


def test_sticky_unknown_still_succeeds_when_a_retry_succeeds():
    rec = Recorder(httpx2.ReadError("reset"), json_response(200, {**WRITE_OK, "replayed": True}))
    with sync_client(rec) as c:
        assert create(c).replayed is True


def test_reads_are_not_made_unknown():
    rec = Recorder(httpx2.ReadTimeout("slow"), QF, QF)
    with sync_client(rec) as c, pytest.raises(kwm.QueueFull):
        c.workspaces.list()


# 2. DaemonUnavailable only when no attempt could have been delivered
def test_daemon_unavailable_only_if_nothing_was_sent_sync_and_async():
    with sync_client(Recorder(httpx2.ConnectError("refused"))) as c, pytest.raises(kwm.DaemonUnavailable):
        create(c)


@pytest.mark.anyio
async def test_daemon_unavailable_only_if_nothing_was_sent_async():
    async with async_client(Recorder(httpx2.ConnectError("refused"))) as c:
        with pytest.raises(kwm.DaemonUnavailable):
            await acreate(c)


# 3. status >= 500 on a write with an unknown code / mismatching status is unknown
@pytest.mark.parametrize(
    "resp,expect",
    [
        (lambda: json_response(502, err("BAD_GATEWAY")), kwm.UnknownOutcome),
        (lambda: json_response(503, err("SOMETHING_NEW")), kwm.UnknownOutcome),
        (lambda: json_response(503, {}), kwm.UnknownOutcome),
        (lambda: httpx2.Response(503, content=b"proxy"), kwm.UnknownOutcome),
        (lambda: json_response(502, err("QUEUE_FULL")), kwm.UnknownOutcome),  # catalogue says 503
        (lambda: json_response(500, err("QUEUE_FULL")), kwm.UnknownOutcome),
        (lambda: json_response(503, err("QUEUE_FULL")), kwm.QueueFull),  # matches the catalogue: definite
        (lambda: json_response(501, err("NOT_IMPLEMENTED")), kwm.DomainError),  # definite 5xx per catalogue
    ],
)
def test_unexpected_5xx_on_write_is_unknown_sync(resp, expect):
    with sync_client(Recorder(resp)) as c, pytest.raises(expect) as ei:
        c.sessions.create("ws_1", client_type="t")  # a never-retried write
    assert type(ei.value) is expect


@pytest.mark.anyio
async def test_unexpected_5xx_on_write_is_unknown_async():
    async with async_client(Recorder(lambda: json_response(503, err("SOMETHING_NEW")))) as c:
        with pytest.raises(kwm.UnknownOutcome):
            await c.sessions.create("ws_1", client_type="t")


# 4. Kaiwen-Operation header and the key
OPH = '{"id":"00000000000000000000000000000001","tool":"memory_remember","client":"c","conversation":"x"}'


def op_call(**kw):
    return raw_call("POST", "/v1/workspaces/ws_1/memories", headers={"Kaiwen-Operation": OPH, **kw.pop("headers", {})}, json_body={"title": "t"}, **kw)


def test_operation_header_key_is_exactly_mcpop_id():
    c = op_call()
    assert c.idempotency_key == "mcpop-00000000000000000000000000000001"
    assert op_call(idempotency_key="mcpop-00000000000000000000000000000001").idempotency_key == c.idempotency_key
    assert op_call(headers={"idempotency-key": "mcpop-00000000000000000000000000000001"}).idempotency_key == c.idempotency_key
    for bad in ("my-own-key", "mcpop-other", "mcpop-"):
        with pytest.raises(ValueError, match="mcpop-0000"):
            op_call(idempotency_key=bad)
    with pytest.raises(ValueError, match="mcpop-0000"):
        op_call(headers={"Idempotency-Key": "other"})


@pytest.mark.parametrize("hdr", ['{"id":"é"}', '{"id":"x","tool":"ü"}', "not json", '{"no":"id"}', '{"id":""}', '{"id":7}'])
def test_operation_header_must_be_ascii_json_with_id(hdr):
    with pytest.raises(ValueError):
        raw_call("POST", "/v1/workspaces/ws_1/memories", headers={"Kaiwen-Operation": hdr}, json_body={})


def test_operation_header_is_sent_with_the_derived_key():
    rec = Recorder(json_response(201, WRITE_OK))
    with sync_client(rec) as c:
        c._transport.run(op_call())
    r = rec.requests[0]
    assert r.headers["idempotency-key"] == "mcpop-00000000000000000000000000000001" and r.headers["kaiwen-operation"] == OPH


# 5. path parameters
@pytest.mark.parametrize("bad", [".", "..", "", None, 5])
def test_bad_path_parameters_rejected_before_any_request(bad):
    rec = Recorder(json_response(200, MEMORY))
    with sync_client(rec) as c:
        for fn in (lambda: c.memories.get(bad, "m"), lambda: c.memories.get("ws", bad), lambda: c.memories.update("ws", bad, expected_revision=1),
                   lambda: c.sessions.get("ws", bad), lambda: c.commits.show("ws", bad), lambda: c.operations.status("ws", bad, principal_id="p", client="c", conversation="x")):
            with pytest.raises(ValueError, match="invalid identifier"):
                fn()
    assert rec.requests == []


@pytest.mark.anyio
async def test_bad_path_parameters_rejected_async():
    rec = Recorder(json_response(200, MEMORY))
    async with async_client(rec) as c:
        for bad in (".", "..", ""):
            with pytest.raises(ValueError):
                await c.memories.get("ws", bad)
    assert rec.requests == []


def test_path_parameter_is_percent_encoded_not_traversed():
    rec = Recorder(json_response(200, MEMORY))
    with sync_client(rec) as c:
        c.memories.get("ws", "a/../b")
    assert rec.requests[0].url.raw_path == b"/v1/workspaces/ws/memories/a%2F..%2Fb"


# 6. next_cursor null is the end
def _pages():
    items = lambda n: [MEMORY | {"id": f"mem_{n}"}]  # noqa: E731
    return [json_response(200, {"items": items(1), "next_cursor": "c1"}), json_response(200, {"items": items(2), "next_cursor": None})]


def test_null_next_cursor_ends_iteration_sync():
    rec = Recorder(*_pages())
    with sync_client(rec) as c:
        assert [m.id for m in c.memories.iter_memories("ws", max_items=50, page_size=1)] == ["mem_1", "mem_2"]
    assert len(rec.requests) == 2


@pytest.mark.anyio
async def test_null_next_cursor_ends_iteration_async():
    rec = Recorder(*_pages())
    async with async_client(rec) as c:
        assert [m.id async for m in c.memories.iter_memories("ws", max_items=50, page_size=1)] == ["mem_1", "mem_2"]
    assert len(rec.requests) == 2

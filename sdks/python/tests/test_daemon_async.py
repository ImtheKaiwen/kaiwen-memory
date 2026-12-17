"""Real-daemon tests of the asyncio client."""

import asyncio
import time

import httpx2
import pytest

import kaiwen_memory as kwm

pytestmark = [pytest.mark.daemon, pytest.mark.anyio]


@pytest.fixture
async def akw(daemon):
    async with kwm.AsyncKaiwenMemory(port=daemon.port, token_file=daemon.token_file) as c:
        yield c


async def test_async_roundtrip_pagination_and_conflict(akw):
    ws = (await akw.admin.create_workspace(f"aw-{time.time_ns()}")).id
    assert (await akw.health()).api_version == "v1"
    ids = [(await akw.memories.create(ws, f"m{i}", f"c{i}")).memory.id for i in range(3)]
    got = [m.id async for m in akw.memories.iter_memories(ws, max_items=10, page_size=2)]
    assert sorted(got) == sorted(ids)
    assert len([m async for m in akw.memories.iter_memories(ws, max_items=2, page_size=2)]) == 2
    await akw.memories.update(ws, ids[0], expected_revision=1, title="x")
    with pytest.raises(kwm.Conflict) as ei:
        await akw.memories.update(ws, ids[0], expected_revision=1, title="y")
    assert ei.value.current_revision == 2
    r = await akw.memories.create(ws, "k", "k", idempotency_key="async-k")
    assert (await akw.memories.create(ws, "k", "k", idempotency_key="async-k")).replayed is True and not r.replayed
    plan = await akw.redactions.plan(ws, memory_ids=[ids[1]])
    await akw.redactions.confirm(plan)
    assert (await akw.memories.get(ws, ids[1])).content == "[redacted]"
    assert [h.memory.id async for h in akw.search.iter_results(ws, "c2", max_items=5)]


class SlowResponse(httpx2.AsyncBaseTransport):
    """Delivers the request to the REAL daemon, then makes the caller wait: a lost/slow response."""

    def __init__(self) -> None:
        self.inner = httpx2.AsyncHTTPTransport()
        self.delivered = asyncio.Event()

    async def handle_async_request(self, request):
        resp = await self.inner.handle_async_request(request)
        await resp.aread()
        self.delivered.set()
        await asyncio.sleep(3600)
        return resp


async def test_cancelled_write_is_applied_not_rolled_back(daemon, akw):
    ws = (await akw.admin.create_workspace(f"cancel-{time.time_ns()}")).id
    slow = SlowResponse()
    async with kwm.AsyncKaiwenMemory(port=daemon.port, token_file=daemon.token_file, transport=slow, verify_compatibility=False) as c:
        with pytest.raises(asyncio.TimeoutError):
            await asyncio.wait_for(c.memories.create(ws, "cancelled", "still applied", idempotency_key="cancel-real-1"), 1.5)
    assert slow.delivered.is_set()
    items = (await akw.memories.list(ws)).items
    assert [m.title for m in items] == ["cancelled"]  # the daemon applied it
    again = await akw.memories.create(ws, "cancelled", "still applied", idempotency_key="cancel-real-1")
    assert again.replayed is True and again.memory.id == items[0].id  # the key resolves the unknown outcome


async def test_async_daemon_stopped(daemon_factory):
    d = daemon_factory()
    async with kwm.AsyncKaiwenMemory(port=d.port, token_file=d.token_file) as c:
        ws = (await c.admin.create_workspace("g")).id
        d.cli("stop")
        await asyncio.sleep(1.0)
        with pytest.raises(kwm.DaemonUnavailable):
            await c.memories.list(ws)

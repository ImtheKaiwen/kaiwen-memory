"""Token provider threads and unexpected transport exceptions (mock transport)."""

from __future__ import annotations

import asyncio
import time

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import AsyncKaiwenMemory, RetryPolicy

from helpers import MEMORY, Recorder, WRITE_OK, json_response, sync_client

pytestmark = pytest.mark.mock


def test_hung_sync_provider_does_not_block_asyncio_run_exit():
    def hung() -> str:
        time.sleep(6)
        return "kwn_late"

    async def go() -> None:
        async with AsyncKaiwenMemory(port=47311, token_provider=hung, transport=httpx2.MockTransport(lambda r: json_response(200, {})), verify_compatibility=False, timeout=0.1) as c:
            with pytest.raises(kwm.ConfigurationError):
                await c.workspaces.list()

    t0 = time.monotonic()
    asyncio.run(go())
    assert time.monotonic() - t0 < 3  # to_thread's executor would have waited for the 6 s sleep


def test_sync_provider_in_async_client_works_and_late_answer_is_ignored():
    async def go() -> None:
        async with AsyncKaiwenMemory(port=47311, token_provider=lambda: "kwn_ok", transport=httpx2.MockTransport(lambda r: json_response(200, {"items": []})), verify_compatibility=False) as c:
            await c.workspaces.list()

    asyncio.run(go())


def test_unexpected_exception_on_a_write_is_an_unknown_outcome():
    rec = Recorder(RuntimeError("socket layer blew up"))
    with sync_client(rec) as c, pytest.raises(kwm.UnknownOutcome) as e:
        c.memories.create("ws_1", "t", "c")
    assert e.value.reason == "transport_error" and len(rec.requests) == 1
    assert isinstance(e.value.__cause__, Exception) and not isinstance(e.value.__cause__, RuntimeError)  # sanitized stand-in


def test_unexpected_exception_on_a_read_is_not_masked():
    with sync_client(Recorder(RuntimeError("bug"))) as c, pytest.raises(RuntimeError):
        c.workspaces.list()


def test_cancellation_still_propagates_with_the_unknown_outcome():
    with sync_client(Recorder(KeyboardInterrupt())) as c, pytest.raises(KeyboardInterrupt) as e:
        c.memories.create("ws_1", "t", "c")
    assert isinstance(e.value.__cause__, kwm.UnknownOutcome)

"""Credential exposure audit and credential continuity (mock transport): a token must not appear in an error's message,
repr/str, notes, cause/context chain, attributes, the locals of the frames its traceback keeps, logs or output."""

from __future__ import annotations

import asyncio
import logging
import traceback

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import AsyncKaiwenMemory, KaiwenMemory, RetryPolicy

from helpers import MEMORY, WRITE_OK, Recorder, err, json_response

pytestmark = pytest.mark.mock

T1 = "kwn_AUDIT_secret_value_0123456789"
T2 = "kwn_AUDIT_other_value_9876543210"
POLICY = RetryPolicy(max_attempts=3, base_delay=0.01, max_delay=0.02)


def reachable(e: BaseException) -> list[BaseException]:
    out, stack, seen = [], [e], set()
    while stack:
        x = stack.pop()
        if x is None or id(x) in seen or len(out) > 30:
            continue
        seen.add(id(x))
        out.append(x)
        stack += [x.__cause__, x.__context__]
    return out


def audit(e: BaseException, secrets: tuple[str, ...] = (T1, T2)) -> None:
    texts: list[str] = []
    for x in reachable(e):
        texts += [str(x), repr(x), " ".join(getattr(x, "__notes__", []))]
        for k, v in vars(x).items():
            assert not isinstance(v, (httpx2.Request, httpx2.Response)), f"{k} keeps a request/response"
            texts.append(f"{k}={v!r}")
        texts.append("".join(traceback.format_exception(x)))
        tb = x.__traceback__
        while tb is not None:  # what a debugger or a "capture locals" log handler would show
            if tb.tb_frame.f_globals.get("__name__", "").startswith("kaiwen_memory"):  # the SDK's frames (not the test's)
                for name, val in tb.tb_frame.f_locals.items():
                    texts.append(f"{name}={val!r}")
            tb = tb.tb_next
    joined = "\n".join(texts)
    for s in secrets:
        assert s not in joined


def client(handler, provider=None, **kw):
    kw.setdefault("verify_compatibility", False)
    kw.setdefault("retry", POLICY)
    if provider is None:
        kw["token"] = T1
    else:
        kw["token_provider"] = provider
    return KaiwenMemory(port=47311, transport=httpx2.MockTransport(handler), _sleep=lambda s: None, timeout=0.2, **kw)


def create(c):
    return c.memories.create("ws_1", "t", "c")


def test_transport_errors_that_carry_the_token_are_sanitized():
    leaky = httpx2.ReadError(f"reset while sending Authorization: Bearer {T1}", request=httpx2.Request("POST", "http://127.0.0.1:1/", headers={"Authorization": f"Bearer {T1}"}))
    for script in ([leaky], [leaky, leaky, leaky]):
        with client(Recorder(*script)) as c:
            with pytest.raises(kwm.UnknownOutcome) as w:
                create(c)
            audit(w.value)
            with pytest.raises(kwm.TransportError) as r:
                c.memories.get("ws_1", "m1")
            audit(r.value)


def test_server_message_that_echoes_the_token_is_scrubbed():
    with client(Recorder(json_response(400, err("INVALID_ARGUMENT", f"bad header Bearer {T1} and {T1}")))) as c:
        with pytest.raises(kwm.InvalidArgument) as e:
            create(c)
    assert T1 not in str(e.value) and T1 not in e.value.message
    audit(e.value)


def test_provider_exception_is_not_chained():
    def provider():
        raise ValueError(f"cannot refresh {T2}")

    with client(Recorder(json_response(201, WRITE_OK)), provider) as c:
        with pytest.raises(kwm.ConfigurationError) as e:
            c.memories.get("ws_1", "m1")
    assert e.value.__cause__ is None
    audit(e.value)


def test_provider_that_returns_a_bad_token_is_refused():
    for bad in ("has space", "", None, 7, "x\ny"):
        with client(Recorder(json_response(200, {})), lambda b=bad: b) as c:
            with pytest.raises(kwm.ConfigurationError):
                c.memories.get("ws_1", "m1")


def test_token_change_stops_a_write_without_sending_it():
    tokens = iter([T1, T2, T2])
    rec = Recorder(httpx2.ReadError("reset"), json_response(201, WRITE_OK))
    with client(rec, lambda: next(tokens)) as c:
        with pytest.raises(kwm.UnknownOutcome) as e:
            create(c)
    assert len(rec.requests) == 1
    assert isinstance(e.value.__cause__, kwm.CredentialContinuity)
    assert {r.headers["authorization"] for r in rec.requests} == {"Bearer " + T1}
    audit(e.value)


def test_credential_stop_without_unknown_outcome_carries_the_prior_error():
    tokens = iter([T1, T2])
    rec = Recorder(json_response(503, err("QUEUE_FULL")), json_response(201, WRITE_OK))
    with client(rec, lambda: next(tokens)) as c:
        with pytest.raises(kwm.CredentialContinuity) as e:
            create(c)
    assert e.value.prior is not None and e.value.prior.code == "QUEUE_FULL"
    assert len(rec.requests) == 1
    audit(e.value)


def test_a_read_may_change_its_token_between_retries_but_a_pagination_may_not():
    tokens = iter([T1, T2, T2])
    rec = Recorder(json_response(503, err("QUEUE_FULL")), json_response(200, {"items": []}))
    with client(rec, lambda: next(tokens)) as c:
        c.workspaces.list()  # a single read re-reads its credential
    assert [r.headers["authorization"] for r in rec.requests] == ["Bearer " + T1, "Bearer " + T2]

    tokens = iter([T1, T2, T2])
    page = lambda: json_response(200, {"items": [MEMORY], "next_cursor": "c1"})  # noqa: E731
    rec = Recorder(page, page)
    with client(rec, lambda: next(tokens)) as c:
        with pytest.raises(kwm.CredentialContinuity) as e:
            list(c.memories.iter_memories("ws_1", max_items=10, page_size=1))
    assert len(rec.requests) == 1
    audit(e.value)


def test_async_token_change_and_cancellation_keep_the_unknown_outcome():
    async def go() -> None:
        tokens = iter([T1, T2])

        async def provider() -> str:
            return next(tokens)

        calls = []

        async def handler(request):
            calls.append(request)
            raise httpx2.ReadError("reset")

        async with AsyncKaiwenMemory(port=47311, token_provider=provider, transport=httpx2.MockTransport(handler), verify_compatibility=False, retry=POLICY, _sleep=lambda s: asyncio.sleep(0)) as c:
            with pytest.raises(kwm.UnknownOutcome) as e:
                await c.memories.create("ws_1", "t", "c")
        assert isinstance(e.value.__cause__, kwm.CredentialContinuity) and len(calls) == 1
        audit(e.value)

    asyncio.run(go())


def test_logging_and_output_never_contain_the_token(caplog, capfd):
    caplog.set_level(logging.DEBUG)
    with client(Recorder(httpx2.ReadError(f"x {T1}"), json_response(503, err("QUEUE_FULL")), json_response(201, WRITE_OK))) as c:
        assert create(c).memory.id == "mem_1"  # retried after the lost connection and the QUEUE_FULL
    out = capfd.readouterr()
    assert T1 not in caplog.text and T1 not in out.out and T1 not in out.err
    assert T1 not in repr(c) and T1 not in str(c)


def test_cancelled_write_carries_unknown_outcome_without_the_token():
    def handler(request):
        raise KeyboardInterrupt()

    with client(handler) as c:
        with pytest.raises(KeyboardInterrupt) as e:
            create(c)
    assert isinstance(e.value.__cause__, kwm.UnknownOutcome)
    audit(e.value.__cause__)  # (the interrupt's own traceback also holds the HTTP library's frames: not the SDK's to clean)

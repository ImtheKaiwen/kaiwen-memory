"""Runs the shared language-neutral cases of sdks/fixtures/retry (format kaiwen-sdk-retry/1) through the real retry
engine (SyncTransport and AsyncTransport over httpx2.MockTransport). The TypeScript SDK runs the same files.

Cancellation (KeyboardInterrupt, asyncio.CancelledError) must propagate unchanged in Python; a write that may have been
delivered carries its unknown outcome as ``__cause__`` of that exception, which is the "UnknownOutcome" of the fixture.
"""

from __future__ import annotations

import asyncio
import json
import random
import time
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import RetryPolicy
from kaiwen_memory._core import Call, CredentialScope, info_for
from kaiwen_memory._transport import AsyncTransport, SyncTransport

pytestmark = pytest.mark.mock

FIXTURES = Path(__file__).resolve().parents[2] / "fixtures" / "retry"
FILES = sorted(FIXTURES.glob("*.json"))
CASES: list[tuple[str, dict, dict]] = []
for _f in FILES:
    _doc = json.loads(_f.read_text(encoding="utf-8"))
    assert _doc["format"] == "kaiwen-sdk-retry/1"
    CASES += [(f"{_f.stem}::{c['id']}", c, _doc["config"]) for c in _doc["cases"]]

CATALOGUE = json.loads((Path(__file__).resolve().parents[3] / "contracts" / "api-catalogue.json").read_text(encoding="utf-8"))
OPS = {o["operation_id"]: o for o in CATALOGUE["operations"]}


def tok(label: str) -> str:
    return f"kwn_synthetic_fixture_token_{label}"


def plan_of(steps: list[dict]) -> list[dict]:
    plans: list[dict] = []
    label, pending_tok, pending_backoff = "A", None, None
    for s in steps:
        k = s["kind"]
        if k == "token_change":
            pending_tok = s["to"]
        elif k == "token_provider_failure":
            pending_tok = "RAISE" if s["mode"] == "raise" else "HANG"
        elif k == "cancel_during_backoff":
            pending_backoff = "cancel"
        elif k == "backoff_error":
            pending_backoff = "error"
        else:
            if pending_tok not in (None, "RAISE", "HANG"):
                label = pending_tok
            plans.append({"token": pending_tok or label, "backoff": pending_backoff, "result": s})
            pending_tok = pending_backoff = None
    return plans


class Harness:
    def __init__(self, case: dict, cfg: dict, is_async: bool) -> None:
        self.case, self.cfg, self.is_async = case, cfg, is_async
        self.plans = plan_of(case["steps"])
        self.sent: list[httpx2.Request] = []
        self.sleeps: list[float] = []
        self.provider_calls = 0
        self.sleep_calls = 0
        self.label = "A"

    # -- the scripted server --
    def handle(self, request: httpx2.Request) -> httpx2.Response:
        self.sent.append(request)
        if len(self.sent) > len(self.plans):
            raise AssertionError("fixture exhausted: the SDK sent more attempts than the case defines")
        r = self.plans[len(self.sent) - 1]["result"]
        k = r["kind"]
        if k == "http":
            body = r.get("body")
            content = b"" if body is None else (body.encode() if isinstance(body, str) else json.dumps(body).encode())
            return httpx2.Response(r["status"], content=content, headers=r.get("headers") or {})
        if k == "transport_error_before_send":
            raise httpx2.ConnectError("refused", request=request)
        if k == "transport_error_after_send":
            if r["detail"] == "timeout":
                raise httpx2.ReadTimeout("timeout", request=request)
            raise httpx2.ReadError("reset", request=request)
        if k == "cancel_during_attempt":
            raise asyncio.CancelledError() if self.is_async else KeyboardInterrupt()
        raise AssertionError(f"unknown step {k}")

    def provider(self) -> str:
        p = self.plans[self.provider_calls] if self.provider_calls < len(self.plans) else None
        self.provider_calls += 1
        if p is None or p["token"] == "RAISE":
            raise RuntimeError(f"provider failed holding {tok(self.label)}")
        if p["token"] == "HANG":
            time.sleep(self.cfg["timeout_ms"] / 1000 * 4)
            return tok("HANG")
        self.label = p["token"]
        return tok(p["token"])

    def _sleep_action(self, seconds: float) -> None:
        nxt = self.plans[self.sleep_calls + 1] if self.sleep_calls + 1 < len(self.plans) else None
        self.sleep_calls += 1
        if nxt and nxt["backoff"] == "cancel":
            raise asyncio.CancelledError() if self.is_async else KeyboardInterrupt()
        if nxt and nxt["backoff"] == "error":
            raise RuntimeError("backoff failed")
        self.sleeps.append(seconds)

    def sync_sleep(self, seconds: float) -> None:
        self._sleep_action(seconds)

    async def async_sleep(self, seconds: float) -> None:
        self._sleep_action(seconds)

    def kwargs(self) -> dict[str, Any]:
        op = OPS[self.case["operation"]]
        path = op["path"]
        import re

        path = re.sub(r"\{([a-z_]+)\}", lambda m: f"{m.group(1)}-1", path)
        kw: dict[str, Any] = {"method": op["method"], "url": path}
        if op["method"] != "GET":
            kw["json"] = {}
        return kw

    def common(self) -> dict[str, Any]:
        c = self.cfg
        return dict(
            timeout=c["timeout_ms"] / 1000,
            retry=RetryPolicy(max_attempts=c["max_attempts"], base_delay=0.2, max_delay=2.0, max_retry_after=c["max_retry_after_ms"] / 1000),
            verify_compatibility=False,
            rng=random.Random(0),
            token_provider=self.provider,
        )

    def call(self, parse=None, params=None) -> Call:
        kw = self.kwargs()
        if params:
            kw["params"] = params
        return Call(info_for(self.case["operation"]), kw, parse)

    # -- run --
    def run_sync(self) -> BaseException | None:
        t = SyncTransport("http://127.0.0.1:1", None, transport=httpx2.MockTransport(self.handle), sleep=self.sync_sleep, **self.common())
        try:
            if self.case["mode"] == "paginate":
                list(t.paginate(lambda cur, n: t.run(self.page_call(cur, n)), max_items=100, page_size=1))
            else:
                t.run(self.call())
        except (Exception, KeyboardInterrupt) as e:
            return e
        finally:
            t.close()
        return None

    def run_async(self) -> BaseException | None:
        async def go() -> BaseException | None:
            t = AsyncTransport("http://127.0.0.1:1", None, transport=httpx2.MockTransport(self.handle), sleep=self.async_sleep, **self.common())
            try:
                if self.case["mode"] == "paginate":
                    async def fetch(cur, n):
                        return await t.run(self.page_call(cur, n))

                    async for _ in t.paginate(fetch, max_items=100, page_size=1):
                        pass
                else:
                    await t.run(self.call())
            except (Exception, asyncio.CancelledError) as e:
                return e
            finally:
                await t.close()
            return None

        return asyncio.run(go())

    def page_call(self, cursor, n) -> Call:
        params = {"limit": n, **({"cursor": cursor} if cursor else {})}
        return self.call(parse=lambda d: SimpleNamespace(items=d["items"], next_cursor=d.get("next_cursor")), params=params)


def outcome_of(err: BaseException | None) -> tuple[str, str | None]:
    if err is None:
        return "Done", None
    if isinstance(err, (KeyboardInterrupt, asyncio.CancelledError)):
        # cancellation propagates unchanged; the unknown outcome of a possibly delivered write rides on __cause__
        return ("UnknownOutcome" if isinstance(err.__cause__, kwm.UnknownOutcome) else "TransportError"), None
    if isinstance(err, kwm.UnknownOutcome):
        return "UnknownOutcome", None
    if isinstance(err, kwm.DaemonUnavailable):
        return "DaemonUnavailable", None
    if isinstance(err, kwm.CredentialContinuity):
        return "CredentialContinuity", None
    if isinstance(err, kwm.ConfigurationError):
        return "CredentialError", None
    if isinstance(err, kwm.TransportError):
        return "TransportError", None
    if isinstance(err, kwm.KaiwenError):
        return "Error", err.code
    return f"Unexpected({type(err).__name__})", None


def chain(err: BaseException | None) -> list[BaseException]:
    out: list[BaseException] = []
    seen: set[int] = set()
    stack = [err] if err is not None else []
    while stack and len(out) < 20:
        e = stack.pop()
        if e is None or id(e) in seen:
            continue
        seen.add(id(e))
        out.append(e)
        stack += [e.__cause__, e.__context__]
    return out


def test_fixture_files_are_found():
    assert len(FILES) >= 8
    assert len(CASES) >= 250


@pytest.mark.parametrize("is_async", [False, True], ids=["sync", "async"])
@pytest.mark.parametrize("name,case,cfg", CASES, ids=[c[0] for c in CASES])
def test_shared_retry_case(name, case, cfg, is_async):
    h = Harness(case, cfg, is_async)
    err = h.run_async() if is_async else h.run_sync()
    got, code = outcome_of(err)
    e = case["expect"]
    assert (len(h.sent), got) == (e["attempts_sent"], e["outcome"]), f"{case['description']} -> {err!r}"
    if e.get("code"):
        assert code == e["code"]
    assert any(isinstance(x, kwm.CredentialContinuity) for x in chain(err)) is e["continuity_stopped"]
    if "sleeps_ms" in e:
        assert [round(s * 1000) for s in h.sleeps] == e["sleeps_ms"]
    # invariants
    op = OPS[case["operation"]]
    if op["retry"] == "never":
        assert len(h.sent) <= 1
    if op["idempotency_key"]:
        assert len({r.headers.get("idempotency-key") for r in h.sent}) == 1
    if op["method"] != "GET":
        assert len({r.headers.get("authorization") for r in h.sent}) <= 1
    for x in chain(err):
        text = " ".join([str(x), repr(x), getattr(x, "message", "") or "", " ".join(getattr(x, "__notes__", []))])
        assert "kwn_synthetic_fixture_token" not in text

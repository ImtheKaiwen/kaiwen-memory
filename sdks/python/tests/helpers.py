"""Shared helpers for the mock-transport tests."""

from __future__ import annotations

import json
from typing import Any, Callable

import httpx2

from kaiwen_memory import AsyncKaiwenMemory, KaiwenMemory, RetryPolicy

TOKEN = "kwn_SYNTHETIC_TOKEN_0123456789abcdef"

MEMORY = {
    "workspace_id": "ws_1", "id": "mem_1", "revision": 1, "kind": "note", "title": "t", "content": "c",
    "status": "active", "importance": 3, "pinned": False, "verification": "unverified", "source_kind": "user",
    "revision_author_kind": "user", "evidence": [], "author": "pr_1", "created_at": "2026-01-01T00:00:00Z",
    "updated_at": "2026-01-01T00:00:00Z", "commit_id": "c_1", "content_sha256": "00", "validity": "current",
}
WRITE_OK = {"memory": MEMORY, "replayed": False}
SESSION = {
    "id": "ses_1", "principal_id": "pr_1", "client_type": "test", "state": "active", "revision": 1, "epoch": 1,
    "unsaved_events": 0, "checkpoint_recommended": False, "created_at": "x", "last_activity_at": "x",
}
HEALTH_OK = {"api_version": "v1", "schema_version": 20, "status": "ok", "version": "0.1.0"}


def err(code: str, message: str = "m", **extra: Any) -> dict[str, Any]:
    return {"error": {"code": code, "message": message, **extra}}


def json_response(status: int, body: Any, headers: dict[str, str] | None = None) -> httpx2.Response:
    return httpx2.Response(status, content=json.dumps(body).encode(), headers={"content-type": "application/json", **(headers or {})})


class Recorder:
    """A scripted server: each call pops the next action (Response, or an exception to raise)."""

    def __init__(self, *script: Any) -> None:
        self.script = list(script)
        self.requests: list[httpx2.Request] = []

    def __call__(self, request: httpx2.Request) -> httpx2.Response:
        self.requests.append(request)
        step = self.script.pop(0) if len(self.script) > 1 else self.script[0]
        if isinstance(step, BaseException):
            raise step
        return step() if callable(step) else step

    @property
    def keys(self) -> list[str | None]:
        return [r.headers.get("Idempotency-Key") for r in self.requests]


def sync_client(handler: Callable[[httpx2.Request], httpx2.Response], *, sleeps: list[float] | None = None, **kw: Any) -> KaiwenMemory:
    kw.setdefault("verify_compatibility", False)
    kw.setdefault("retry", RetryPolicy(max_attempts=3, base_delay=0.01, max_delay=0.02))
    return KaiwenMemory(port=47311, token=TOKEN, transport=httpx2.MockTransport(handler), _sleep=(sleeps.append if sleeps is not None else (lambda s: None)), **kw)


def async_client(handler: Callable[[httpx2.Request], Any], *, sleeps: list[float] | None = None, **kw: Any) -> AsyncKaiwenMemory:
    async def nosleep(s: float) -> None:
        if sleeps is not None:
            sleeps.append(s)

    kw.setdefault("verify_compatibility", False)
    kw.setdefault("retry", RetryPolicy(max_attempts=3, base_delay=0.01, max_delay=0.02))
    return AsyncKaiwenMemory(port=47311, token=TOKEN, transport=httpx2.MockTransport(handler), _sleep=nosleep, **kw)

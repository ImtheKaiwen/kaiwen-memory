"""Runs the language-neutral cases of contracts/conformance/cases/*.json THROUGH the SDK.

Every request goes through ``KaiwenMemory._transport.run(raw_call(...))`` - the same transport,
authentication, error mapping and unknown-outcome rules as the public client - never raw httpx.
A successful call yields (status, json); a failed one raises a ``KaiwenError`` that is turned
back into the status and error object the case expects.
"""

from __future__ import annotations

import json
import re
import time
from pathlib import Path
from typing import Any

import httpx2

import kaiwen_memory as kwm
from kaiwen_memory import _catalogue
from kaiwen_memory._transport import raw_call

CASES = sorted((Path(__file__).resolve().parents[3] / "contracts" / "conformance" / "cases").glob("*.json"))
INVALID_TOKEN = "kwn_" + "0" * 64  # well formed, unknown
KNOWN_EXPECT = {"status", "code", "equals", "present", "absent", "null", "length", "contains", "not_contains", "transport"}
KNOWN_STEP = {"as", "method", "path", "headers", "body", "raw_body", "content_type", "expect", "save", "eventually", "action"}


class Failure(AssertionError):
    pass


class LostResponse(httpx2.BaseTransport):
    """send_and_drop: the REAL daemon receives and applies the request; the response never reaches the caller."""

    def __init__(self) -> None:
        self.inner = httpx2.HTTPTransport()

    def handle_request(self, request):
        resp = self.inner.handle_request(request)
        resp.read()
        raise httpx2.ReadError("simulated lost response")


def pointer(doc: Any, ptr: str) -> tuple[bool, Any]:
    cur = doc
    for part in [p.replace("~1", "/").replace("~0", "~") for p in ptr.split("/")[1:]]:
        if isinstance(cur, list) and part.isdigit() and int(part) < len(cur):
            cur = cur[int(part)]
        elif isinstance(cur, dict) and part in cur:
            cur = cur[part]
        else:
            return False, None
    return True, cur


def subst(value: Any, saved: dict[str, Any]) -> Any:
    if isinstance(value, str):
        m = re.fullmatch(r"\{(\w+)\}", value)
        if m and m.group(1) in saved:
            return saved[m.group(1)]  # keeps the JSON type
        return re.sub(r"\{(\w+)\}", lambda mm: str(saved[mm.group(1)]) if mm.group(1) in saved else mm.group(0), value)
    if isinstance(value, list):
        return [subst(v, saved) for v in value]
    if isinstance(value, dict):
        return {k: subst(v, saved) for k, v in value.items()}
    return value


def error_body(e: kwm.KaiwenError) -> dict[str, Any]:
    detail = {k: getattr(e, k) for k in ("code", "message", "field", "items", "expected_revision", "current_revision") if getattr(e, k) is not None}
    return {"error": detail}


def check(step: dict[str, Any], status: int | None, body: Any, saved: dict[str, Any], where: str) -> None:
    exp = subst(step.get("expect") or {}, saved)
    unknown = set(exp) - KNOWN_EXPECT
    if unknown:
        raise Failure(f"{where}: unknown expectation keys {sorted(unknown)}")
    if "status" not in exp:
        raise Failure(f"{where}: a checked step must state its status")
    if status != exp["status"]:
        raise Failure(f"{where}: status {status} != {exp['status']} body={json.dumps(body)[:300]}")
    if "code" in exp:
        assert exp["code"] in _catalogue.ERRORS, f"{where}: code {exp['code']} is not in the catalogue"
        got = body.get("error", {}).get("code") if isinstance(body, dict) else None
        if got != exp["code"]:
            raise Failure(f"{where}: code {got} != {exp['code']}")
    for ptr, want in (exp.get("equals") or {}).items():
        ok, got = pointer(body, ptr)
        if not ok or got != want:
            raise Failure(f"{where}: {ptr} = {got!r} (found={ok}) != {want!r}")
    for ptr in exp.get("present") or []:
        ok, got = pointer(body, ptr)
        if not ok or got is None:
            raise Failure(f"{where}: {ptr} missing")
    for ptr in exp.get("absent") or []:
        ok, got = pointer(body, ptr)
        if ok and got is not None:
            raise Failure(f"{where}: {ptr} unexpectedly present")
    for ptr in exp.get("null") or []:  # the key is present AND its value is JSON null
        ok, got = pointer(body, ptr)
        if not ok or got is not None:
            raise Failure(f"{where}: {ptr} must be present and null (found={ok}, value={got!r})")
    for ptr, n in (exp.get("length") or {}).items():
        ok, got = pointer(body, ptr)
        if not ok or len(got) != n:
            raise Failure(f"{where}: len({ptr}) = {len(got) if ok else None} != {n}")
    text = json.dumps(body)
    if "contains" in exp and exp["contains"] not in text:
        raise Failure(f"{where}: response lacks {exp['contains']!r}")
    if "not_contains" in exp and exp["not_contains"] in text:
        raise Failure(f"{where}: response contains {exp['not_contains']!r}")


class Runner:
    def __init__(self, daemon: Any) -> None:
        self.d = daemon
        self.saved: dict[str, Any] = {}
        self.clients: dict[str | None, kwm.KaiwenMemory] = {}
        self.executed = 0

    def client(self, who: str | None, transport: Any = None) -> kwm.KaiwenMemory:
        token = {None: None, "anonymous": None, "owner": self.d.owner_token, "invalid": INVALID_TOKEN}.get(who, who)
        if transport is not None:
            return kwm.KaiwenMemory(port=self.d.port, token=token, verify_compatibility=False, transport=transport, timeout=5.0)
        key = token
        if key not in self.clients:
            self.clients[key] = kwm.KaiwenMemory(port=self.d.port, token=token, verify_compatibility=False, timeout=5.0)
        return self.clients[key]

    def call(self, client: kwm.KaiwenMemory, step: dict[str, Any]) -> tuple[int | None, Any, kwm.KaiwenError | None]:
        headers = {k: (json.dumps(v, separators=(",", ":")) if isinstance(v, dict) else v) for k, v in subst(step.get("headers") or {}, self.saved).items()}
        raw = step.get("raw_body")
        c = raw_call(
            step["method"],
            subst(step["path"], self.saved),
            headers=headers,
            json_body=subst(step["body"], self.saved) if "body" in step else None,
            content=raw.encode() if raw is not None else None,
            content_type=step.get("content_type") or ("application/json" if raw is not None else None),
        )
        try:
            status, body = client._transport.run(c)
            return status, body, None
        except kwm.UnknownOutcome as e:
            return None, None, e
        except kwm.TransportError as e:
            return None, None, e
        except kwm.KaiwenError as e:
            return e.status, error_body(e), e

    def run(self, case: dict[str, Any]) -> int:
        assert case["format"] == "kaiwen-conformance/1"
        for i, step in enumerate(case["steps"], 1):
            where = f"{case['id']} step {i}"
            extra = set(step) - KNOWN_STEP
            if extra:
                raise Failure(f"{where}: unknown step keys {sorted(extra)}")
            action = step.get("action")
            if action == "stop_daemon":
                self.d.cli("stop")
                time.sleep(1.0)
            elif action == "send_and_drop":
                c = self.client(step.get("as", "owner"), transport=LostResponse())
                status, body, err = self.call(c, step)
                if not isinstance(err, kwm.UnknownOutcome):  # the SDK must report the lost response as unknown
                    raise Failure(f"{where}: expected UnknownOutcome, got {err!r}")
                c.close()
            else:
                self.step(step, where)
            self.executed += 1
        return self.executed

    def step(self, step: dict[str, Any], where: str) -> None:
        client = self.client(subst(step.get("as", "owner"), self.saved))
        tries = 60 if step.get("eventually") else 1
        for attempt in range(tries):
            status, body, err = self.call(client, step)
            exp = step.get("expect") or {}
            if exp.get("transport") == "unavailable":
                if not isinstance(err, kwm.DaemonUnavailable):
                    raise Failure(f"{where}: expected DaemonUnavailable, got {err!r}")
                return
            if err is not None and status is None:
                raise Failure(f"{where}: transport failure {err!r}")
            try:
                check(step, status, body, self.saved, where)
                break
            except Failure:
                if attempt == tries - 1:
                    raise
                time.sleep(0.1)
        for name, ptr in (step.get("save") or {}).items():
            ok, val = pointer(body, ptr)
            if not ok:
                raise Failure(f"{where}: cannot save {name} from {ptr}")
            self.saved[name] = val

    def close(self) -> None:
        for c in self.clients.values():
            c.close()

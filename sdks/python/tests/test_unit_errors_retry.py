"""Unit tests: error mapping, the retry decision table versus the catalogue, key handling."""

import importlib.util
import json
import random
import re
from pathlib import Path

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import _catalogue, errors
from kaiwen_memory._config import RetryPolicy
from kaiwen_memory._core import Call, CallState, Done, Fail, Retry, info_for, parse_retry_after, raw_info

REPO = Path(__file__).resolve().parents[3]
CATALOGUE = json.loads((REPO / "contracts" / "api-catalogue.json").read_text(encoding="utf-8"))
SRC = Path(kwm.__file__).parent


def _load_script(name):
    spec = importlib.util.spec_from_file_location(name, SRC.parent.parent / "scripts" / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


# ---- drift: the checked-in table equals the catalogue ------------------------------------------

def test_catalogue_table_matches_contract_exactly():
    gen = _load_script("gen_catalogue_table")
    current = (SRC / "_catalogue.py").read_bytes().decode().replace("\r\n", "\n")
    assert current == gen.render(), "run scripts/gen_catalogue_table.py"
    ops = CATALOGUE["operations"]
    assert len(ops) == len(_catalogue.OPERATIONS) == 77
    for o in ops:
        assert _catalogue.OPERATIONS[o["operation_id"]] == (o["method"], o["path"], o["auth"], o["retry"], o["idempotency_key"], o["expected_revision_required"], o["cursor_pagination"])
    for e in CATALOGUE["errors"]:
        assert _catalogue.ERRORS[e["code"]] == (e["status"], e["retry"], e["outcome_unknown"])
    assert len(_catalogue.ERRORS) == len(CATALOGUE["errors"]) == 74
    assert _catalogue.API_VERSION == CATALOGUE["versions"]["api"]["value"] == kwm.SUPPORTED_API


def test_async_resources_are_derived_from_sync():
    gen = _load_script("gen_async_resources")
    current = (SRC / "aresources.py").read_bytes().decode().replace("\r\n", "\n")
    assert current == gen.transform((SRC / "resources.py").read_bytes().decode().replace("\r\n", "\n"))


def test_generated_layer_records_generator_and_contract():
    gen = json.loads((SRC / "_generated" / "GENERATION.json").read_text())
    assert gen["generator"] == "openapi-python-client version: 0.30.0"
    assert gen["contract_version"] == _catalogue.CONTRACT_VERSION


# ---- every error code of the catalogue maps ------------------------------------------------------

GENERIC = {
    "INVALID_ARGUMENT": errors.InvalidArgument, "UNAUTHENTICATED": errors.Unauthenticated, "FORBIDDEN": errors.Forbidden,
    "NOT_FOUND": errors.NotFound, "CONFLICT": errors.Conflict, "ALREADY_EXISTS": errors.AlreadyExists,
    "IDEMPOTENCY_MISMATCH": errors.IdempotencyMismatch, "PAYLOAD_TOO_LARGE": errors.PayloadTooLarge,
    "QUEUE_FULL": errors.QueueFull, "TIMEOUT": errors.Timeout, "INTERNAL": errors.Internal, "RATE_LIMITED": errors.RateLimited,
}


def _state(op="get_memory", **kw):
    return CallState(Call(info_for(op), {"method": "get", "url": "/x"}), RetryPolicy(**kw), None, random.Random(1))


@pytest.mark.parametrize("e", CATALOGUE["errors"], ids=lambda e: e["code"])
def test_every_catalogue_code_maps_and_keeps_its_identity(e):
    st = _state()
    body = json.dumps({"error": {"code": e["code"], "message": "m", "field": "f", "items": [{"a": 1}], "expected_revision": 1, "current_revision": 2}}).encode()
    err = st.error_from_response(e["status"], {}, body)
    assert err.code == e["code"] and err.status == e["status"]
    assert type(err) is GENERIC.get(e["code"], errors.DomainError)
    assert (err.field, err.items, err.expected_revision, err.current_revision) == ("f", [{"a": 1}], 1, 2)
    assert isinstance(err, kwm.KaiwenError)


def test_unknown_future_code_is_representable():
    st = _state()
    err = st.error_from_response(418, {}, json.dumps({"error": {"code": "TEAPOT_OVERFLOW", "message": "later contract"}}).encode())
    assert type(err) is errors.DomainError and err.code == "TEAPOT_OVERFLOW" and err.status == 418
    assert "TEAPOT_OVERFLOW" in str(err)


@pytest.mark.parametrize("body", [b"", b"not json", b"[]", b'{"error": "x"}', b'{"error": {"message": "no code"}}', b'{"error": {"code": 7}}'])
def test_non_envelope_errors_are_not_errors_of_the_daemon(body):
    # not the documented error object (string code and message): no daemon error is invented; the engine fails conservatively
    assert _state().error_from_response(502, {}, body) is None


def test_daemon_unavailable_is_not_not_found():
    assert not issubclass(errors.DaemonUnavailable, errors.NotFound)
    assert not issubclass(errors.NotFound, errors.DaemonUnavailable)
    assert issubclass(errors.UnknownOutcome, errors.TransportError)


# ---- retry decision table vs catalogue -------------------------------------------------------------

def _decisions(op_id):
    """What the state machine does for each failure kind, one attempt in."""
    out = {}
    for name, resp in {"429": (429, {}, b'{"error":{"code":"RATE_LIMITED","message":"m"}}'), "503": (503, {}, b'{"error":{"code":"QUEUE_FULL","message":"m"}}'),
                       "504": (504, {}, b'{"error":{"code":"TIMEOUT","message":"m"}}'), "500": (500, {}, b'{"error":{"code":"INTERNAL","message":"m"}}'),
                       "409": (409, {}, b'{"error":{"code":"CONFLICT","message":"m"}}'), "403": (403, {}, b'{"error":{"code":"FORBIDDEN","message":"m"}}'),
                       "400": (400, {}, b'{"error":{"code":"INVALID_ARGUMENT","message":"m"}}')}.items():
        st = _state(op_id); st.begin()
        out[name] = type(st.on_response(*resp)).__name__
    for name, exc in {"refused": httpx2.ConnectError("x"), "reset": httpx2.ReadError("x"), "timeout": httpx2.ReadTimeout("x")}.items():
        st = _state(op_id); st.begin()
        out[name] = type(st.on_exception(exc)).__name__
    return out


@pytest.mark.parametrize("op", CATALOGUE["operations"], ids=lambda o: o["operation_id"])
def test_retry_table_drives_every_operation(op):
    d = _decisions(op["operation_id"])
    retriable = op["retry"] in ("safe", "same_idempotency_key", "natural_key")
    for k in ("429", "503", "504", "500", "refused", "reset", "timeout"):
        assert (d[k] == "Retry") == retriable, (op["operation_id"], k, d)
    for k in ("409", "403", "400"):  # never retried, whatever the operation
        assert d[k] == "Fail"
    info = info_for(op["operation_id"])
    assert info.idempotency_key == op["idempotency_key"]
    assert info.is_write == (op["retry"] != "safe")


def test_retries_are_bounded_and_unknown_after_exhaustion():
    st = _state("create_memory", max_attempts=3)
    kinds = []
    for _ in range(3):
        st.begin()
        kinds.append(type(st.on_response(504, {}, b'{"error":{"code":"TIMEOUT","message":"m"}}')).__name__)
    assert kinds == ["Retry", "Retry", "Fail"]
    # exhausted write: unknown outcome carrying the key; exhausted read: the mapped error
    st = _state("create_memory", max_attempts=1); st.begin()
    step = st.on_response(504, {}, b'{"error":{"code":"TIMEOUT","message":"m"}}')
    assert isinstance(step, Fail) and isinstance(step.error, errors.UnknownOutcome)
    assert step.error.idempotency_key and step.error.idempotency_key.startswith("kwpy-") and step.error.server_code == "TIMEOUT"
    st = _state("get_memory", max_attempts=1); st.begin()
    step = st.on_response(504, {}, b'{"error":{"code":"TIMEOUT","message":"m"}}')
    assert type(step.error) is errors.Timeout


def test_write_outcome_unknown_matrix():
    # never-retried write: TIMEOUT/INTERNAL/5xx -> UnknownOutcome; 503 QUEUE_FULL and 4xx are definite
    for status, code, cls in [(504, "TIMEOUT", errors.UnknownOutcome), (500, "INTERNAL", errors.UnknownOutcome), (502, "BAD_GATEWAY", errors.UnknownOutcome),
                              (503, "QUEUE_FULL", errors.QueueFull), (409, "CONFLICT", errors.Conflict), (403, "FORBIDDEN", errors.Forbidden), (429, "RATE_LIMITED", errors.RateLimited)]:
        st = _state("create_session"); st.begin()
        step = st.on_response(status, {}, json.dumps({"error": {"code": code, "message": "m"}}).encode())
        assert type(step) is Fail and type(step.error) is cls, (status, code)


def test_success_malformed_body_is_unknown_for_writes_not_for_reads():
    st = _state("create_session", max_attempts=1); st.begin()
    st.call.parse = lambda d: d["missing"]
    assert isinstance(st.on_response(201, {}, b"{}").error, errors.UnknownOutcome)
    st = _state("get_memory", max_attempts=1); st.begin()
    step = st.on_response(200, {}, b"<html>")
    assert type(step.error) is errors.TransportError


def test_non_http_exceptions_are_not_swallowed():
    st = _state(); st.begin()
    with pytest.raises(ZeroDivisionError):
        st.on_exception(ZeroDivisionError())


def test_retry_after_parsing_and_cap():
    assert parse_retry_after("3") == 3.0 and parse_retry_after(None) is None and parse_retry_after("soon") is None
    assert parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT") == 0.0
    st = _state(max_retry_after=5.0); st.begin()
    body = b'{"error":{"code":"RATE_LIMITED","message":"m"}}'
    assert st.on_response(429, {"retry-after": "2"}, body) == Retry(2.0, "http 429")
    st = _state(max_retry_after=5.0); st.begin()
    step = st.on_response(429, {"retry-after": "120"}, body)
    assert isinstance(step, Fail) and step.error.retry_after == 120.0  # surfaced, not slept for


def test_idempotency_key_generated_once_per_logical_call_and_unique_between_calls():
    a = Call(info_for("create_memory"), {"method": "post", "url": "/x"})
    b = Call(info_for("create_memory"), {"method": "post", "url": "/x"})
    assert a.idempotency_key and a.idempotency_key != b.idempotency_key
    assert re.fullmatch(r"[A-Za-z0-9._:-]{1,128}", a.idempotency_key)
    assert Call(info_for("create_session"), {"method": "post", "url": "/x"}).idempotency_key is None  # not honoured: none sent
    assert Call(info_for("get_memory"), {"method": "get", "url": "/x"}).idempotency_key is None


def test_raw_calls_are_never_retried():
    st = CallState(Call(raw_info("GET"), {"method": "get", "url": "/x"}), RetryPolicy(), None, random.Random(1)); st.begin()
    assert not raw_info("GET").retriable and isinstance(st.on_response(503, {}, b"{}"), Fail)
    assert not raw_info("POST").retriable and raw_info("POST").is_write and not raw_info("GET").is_write
    st2 = CallState(Call(raw_info("GET"), {"method": "get", "url": "/x"}), RetryPolicy(), None, random.Random(1)); st2.begin()
    assert isinstance(st2.on_exception(httpx2.ConnectError("x")), Fail)


def test_backoff_is_jittered_and_bounded():
    st = _state(base_delay=0.2, max_delay=2.0)
    seen = set()
    for attempt in range(1, 8):
        st.attempt = attempt
        d = st._backoff()
        assert 0 < d <= 2.0
        seen.add(round(d, 6))
    assert len(seen) > 3


# ---- the exposed surface ----------------------------------------------------------------------------

ALLOWED_OPS = set("""list_workspaces create_workspace list_projects create_project list_memories get_memory create_memory update_memory archive_memory
revert_memory memory_history search list_evidence add_evidence verify_evidence list_relations add_relation list_commits show_commit diff_commit diff_revisions
list_sessions create_session get_session end_session resume_session purge_session redact list_checkpoints create_checkpoint get_checkpoint compile_context get_receipt
list_consents grant_consent revoke_consent operation_status health me""".split())


def test_exposed_operations_are_a_reviewed_subset_of_the_catalogue():
    used = set()
    for f in ("resources.py", "client.py", "_transport.py"):
        used |= set(re.findall(r'(?:_call|info_for)\(\s*"(\w+)"', (SRC / f).read_text(encoding="utf-8")))
    assert used == ALLOWED_OPS, (used ^ ALLOWED_OPS)
    assert used <= set(_catalogue.OPERATIONS)
    # nothing destructive or administrative by default
    forbidden = {"backup", "shutdown", "create_principal", "revoke_principal", "rotate_token", "set_token_expiry", "set_grant", "indexing_pause", "indexing_resume",
                 "create_space", "activate_space", "remove_relation", "revert_commit", "capture", "submit_events", "set_sharing", "set_provider", "set_binding", "set_default_sharing"}
    assert not (used & forbidden)
    # irreversible operations exist only behind plan/confirm
    text = (SRC / "resources.py").read_text(encoding="utf-8")
    assert text.count('_call("redact"') == 2 and text.count('_call("purge_session"') == 2
    assert not hasattr(kwm.KaiwenMemory(port=1).redactions, "redact") and not hasattr(kwm.KaiwenMemory(port=1).sessions, "purge")


def test_not_exposed_capabilities_are_absent():
    words = " ".join(c["capability"] for c in CATALOGUE["not_exposed"])
    assert "branches_and_merge" in words
    text = "".join((SRC / f).read_text(encoding="utf-8") for f in ("resources.py", "client.py", "aclient.py"))
    for needle in ("branch", "merge", "historical", "dense", "hybrid", "restore", "lineage", "ledger", "integration", "recover", "reset_owner", "model_package"):
        assert needle not in text.lower().replace("revert", ""), needle

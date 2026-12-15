"""Unit tests: configuration, loopback policy, credential handling and redaction."""

import logging
import pickle
import traceback

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import ConfigurationError, KaiwenMemory, RetryPolicy, Token
from kaiwen_memory._config import is_loopback_host, validate_base_url

from helpers import HEALTH_OK, TOKEN, MEMORY, Recorder, err, json_response, sync_client


@pytest.mark.parametrize("host", ["127.0.0.1", "127.9.9.9", "localhost", "LOCALHOST", "[::1]", "::1"])
def test_loopback_hosts_accepted(host):
    assert is_loopback_host(host)


@pytest.mark.parametrize("host", ["example.com", "10.0.0.5", "192.168.1.1", "0.0.0.0", "evil.localhost.example.com", "169.254.1.1", "[::]"])
def test_non_loopback_hosts_refused(host):
    assert not is_loopback_host(host)
    h = f"[{host.strip('[]')}]" if ":" in host else host
    with pytest.raises(ConfigurationError, match="non-loopback"):
        KaiwenMemory(f"http://{h}:47311")


def test_non_loopback_needs_explicit_opt_in():
    c = KaiwenMemory("http://10.1.2.3:47311", allow_non_loopback=True)
    assert "10.1.2.3" in repr(c)
    c.close()


@pytest.mark.parametrize(
    "url",
    ["http://127.0.0.1", "127.0.0.1:1234", "ftp://127.0.0.1:1", "http://user:pw@127.0.0.1:1", "http://127.0.0.1:1/v1", "http://127.0.0.1:1/?x=1", "http://:1", ""],
)
def test_bad_base_urls_refused(url):
    with pytest.raises(ConfigurationError):
        validate_base_url(url, allow_non_loopback=False)


def test_exactly_one_of_base_url_or_port():
    with pytest.raises(ConfigurationError):
        KaiwenMemory()
    with pytest.raises(ConfigurationError):
        KaiwenMemory("http://127.0.0.1:1", port=1)
    with pytest.raises(ConfigurationError):
        KaiwenMemory(port=0)
    with KaiwenMemory(port=47311) as c:
        assert "127.0.0.1:47311" in repr(c)


def test_token_sources_explicit_only(tmp_path, monkeypatch):
    f = tmp_path / "owner.token"
    f.write_text(TOKEN + "\n", encoding="utf-8")
    monkeypatch.setenv("KAIWEN_MEMORY_TOKEN", "kwn_FROM_ENV")  # never read
    monkeypatch.chdir(tmp_path)
    seen = Recorder(json_response(200, {"items": []}))
    with KaiwenMemory(port=47311, token_file=f, verify_compatibility=False, transport=httpx2.MockTransport(seen)) as c:
        c.workspaces.list()
    assert seen.requests[0].headers["Authorization"] == f"Bearer {TOKEN}"  # stripped, from the given file only
    # no token at all: no Authorization header, nothing is discovered
    seen2 = Recorder(json_response(200, {"items": []}))
    with KaiwenMemory(port=47311, verify_compatibility=False, transport=httpx2.MockTransport(seen2)) as c:
        c.workspaces.list()
    assert "Authorization" not in seen2.requests[0].headers


def test_token_conflicts_and_bad_files(tmp_path):
    with pytest.raises(ConfigurationError):
        KaiwenMemory(port=1, token="a", token_file=tmp_path / "x")
    with pytest.raises(ConfigurationError, match="cannot read token_file"):
        KaiwenMemory(port=1, token_file=tmp_path / "missing")
    empty = tmp_path / "empty"
    empty.write_text("  \n")
    with pytest.raises(ConfigurationError, match="empty"):
        KaiwenMemory(port=1, token_file=empty)
    with pytest.raises(ConfigurationError):
        KaiwenMemory(port=1, token="   ")


def test_token_never_in_repr_or_str():
    c = KaiwenMemory(port=1, token=TOKEN)
    t = Token(TOKEN)
    for obj in (c, t, c._transport._token, [c], {"c": c}, RetryPolicy()):
        assert TOKEN not in repr(obj) and TOKEN not in str(obj)
    with pytest.raises(TypeError):
        pickle.dumps(t)
    c.close()


def _server_echoing_token(request):
    # a hostile or buggy server that echoes the credential back in an error message
    tok = request.headers["Authorization"].removeprefix("Bearer ")
    return json_response(403, err("FORBIDDEN", f"bad credential {tok}"))


def test_token_never_in_errors_or_tracebacks():
    with sync_client(_server_echoing_token) as c:
        with pytest.raises(kwm.Forbidden) as ei:
            c.workspaces.list()
    text = str(ei.value) + repr(ei.value) + "".join(traceback.format_exception(ei.value)) + str(vars(ei.value))
    assert TOKEN not in text
    # a transport failure: the underlying exception chain is included in the traceback
    with sync_client(Recorder(httpx2.ReadError("reset"))) as c:
        with pytest.raises(kwm.UnknownOutcome) as ei:
            c.sessions.create("ws_1", client_type="t")
    text = "".join(traceback.format_exception(ei.value)) + str(vars(ei.value))
    assert TOKEN not in text


def test_token_never_in_logs(caplog):
    caplog.set_level(logging.DEBUG)
    for name in ("kaiwen_memory", "httpx2", "httpcore2", ""):
        logging.getLogger(name).setLevel(logging.DEBUG)
    rec = Recorder(json_response(429, err("RATE_LIMITED"), {"Retry-After": "0"}), json_response(200, {"items": []}))
    with sync_client(rec) as c:
        c.workspaces.list()
        with pytest.raises(kwm.KaiwenError):
            sync_client(_server_echoing_token).workspaces.list()
    assert caplog.records, "debug logging should have produced records"
    assert all(TOKEN not in r.getMessage() for r in caplog.records)
    assert all(TOKEN not in str(r.__dict__) for r in caplog.records)


def test_no_redirects_followed_with_credential():
    rec = Recorder(httpx2.Response(307, headers={"location": "http://evil.example/steal"}))
    with sync_client(rec) as c, pytest.raises(kwm.TransportError) as ei:
        c.workspaces.list()
    assert ei.value.status == 307
    assert len(rec.requests) == 1  # never followed; the credential did not leave


def test_user_agent_and_headers():
    rec = Recorder(json_response(200, {"items": []}))
    with sync_client(rec) as c:
        c.workspaces.list()
    h = rec.requests[0].headers
    assert h["user-agent"].startswith("kaiwen-memory-python/0.1.0.dev0")
    assert h["accept"] == "application/json"


def test_compat_check_once_and_mismatch():
    rec = Recorder(json_response(200, HEALTH_OK), json_response(200, {"items": []}))
    with sync_client(rec, verify_compatibility=True) as c:
        c.workspaces.list()
        c.workspaces.list()
    paths = [r.url.path for r in rec.requests]
    assert paths == ["/v1/health", "/v1/workspaces", "/v1/workspaces"]  # health once
    bad = Recorder(json_response(200, {**HEALTH_OK, "api_version": "v2"}))
    with sync_client(bad, verify_compatibility=True) as c:
        with pytest.raises(kwm.CompatibilityError, match="v2"):
            c.workspaces.list()
        with pytest.raises(kwm.CompatibilityError):
            c.health()
    assert kwm.SUPPORTED_API == "v1"


def test_expected_revision_is_mandatory_and_validated():
    c = sync_client(Recorder(json_response(200, {"memory": MEMORY, "replayed": False})))
    with pytest.raises(TypeError):
        c.memories.update("ws", "m", title="x")  # type: ignore[call-arg]
    for bad in (0, -1, True, "1", None):
        with pytest.raises(ValueError):
            c.memories.update("ws", "m", expected_revision=bad, title="x")  # type: ignore[arg-type]


def test_bad_idempotency_key_refused_locally():
    c = sync_client(Recorder(json_response(200, {"memory": MEMORY, "replayed": False})))
    for bad in ("", "has space", "x" * 129, "ü"):
        with pytest.raises(ValueError, match="idempotency_key"):
            c.memories.create("ws", "t", idempotency_key=bad)

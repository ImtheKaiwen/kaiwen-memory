"""Fixtures: a throwaway real daemon (synthetic data only) and helpers."""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import pytest

from kaiwen_memory import KaiwenMemory
from kaiwen_memory._transport import raw_call

DEFAULT_BIN = "C:/dev/active/kaiwen-ai/_sdk-test-bin/kaiwen-memory.exe"
REPO = Path(__file__).resolve().parents[3]


@pytest.fixture(scope="session")
def anyio_backend():
    return "asyncio"


def _free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Daemon:
    """A real daemon on a temp vault. All data is synthetic and deleted afterwards."""

    def __init__(self, binary: str) -> None:
        self.bin = binary
        self.root = Path(tempfile.mkdtemp(prefix="kwpy-"))
        self.vault = self.root / "vault"
        self.env = {**os.environ, "KAIWEN_MEMORY_DIR": str(self.vault), "KAIWEN_ANCHOR_DIR": str(self.root / "anchor")}
        self.port = 0
        self.token_file = ""
        self.stopped = False

    def cli(self, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
        return subprocess.run([self.bin, *args], env=self.env, capture_output=True, text=True, timeout=60, check=check)

    def start(self) -> Daemon:
        init = json.loads(self.cli("init", "--json").stdout)
        self.token_file = init["token_file"]
        self.port = _free_port()
        self.cli("start", "--port", str(self.port))
        deadline = time.time() + 20
        while time.time() < deadline:
            try:
                with KaiwenMemory(port=self.port, verify_compatibility=False, retry=None) as c:
                    c.health()
                return self
            except Exception:
                time.sleep(0.2)
        raise RuntimeError("daemon did not become healthy")

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    @property
    def owner_token(self) -> str:
        return Path(self.token_file).read_text(encoding="utf-8").strip()

    def client(self, token: str | None = None, **kw) -> KaiwenMemory:
        if token is None and "token_file" not in kw:
            kw["token_file"] = self.token_file
        return KaiwenMemory(port=self.port, token=token, **kw)

    def raw(self, token: str | None, method: str, path: str, body=None):
        """Low-level request through the SDK transport (admin setup: principals, grants)."""
        with KaiwenMemory(port=self.port, token=token, verify_compatibility=False) as c:
            return c._transport.run(raw_call(method, path, json_body=body))

    def principal(self, name: str, kind: str, workspace_id: str | None = None, **grant) -> tuple[str, str]:
        """Create a synthetic principal; optionally grant it rights on a workspace. -> (id, token)."""
        _, p = self.raw(self.owner_token, "POST", "/v1/principals", {"name": name, "kind": kind})
        pid, tok = p["principal"]["id"], p["token"]
        if workspace_id and grant:
            self.raw(self.owner_token, "PUT", f"/v1/workspaces/{workspace_id}/grants/{pid}", grant)
        return pid, tok

    def runtime_pid(self) -> int | None:
        try:
            return json.loads((self.vault / "runtime.json").read_text())["pid"]
        except Exception:
            return None

    def stop(self) -> None:
        if self.stopped:
            return
        pid = self.runtime_pid()
        try:
            self.cli("stop", check=False)
        finally:
            time.sleep(0.5)
            if pid and _alive(pid):
                subprocess.run(["taskkill", "/PID", str(pid), "/F"] if sys.platform == "win32" else ["kill", "-9", str(pid)], capture_output=True)
            self.stopped = True
            shutil.rmtree(self.root, ignore_errors=True)


def _alive(pid: int) -> bool:
    if sys.platform == "win32":
        out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}"], capture_output=True, text=True).stdout
        return "kaiwen-memory" in out.lower()
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def _binary() -> str:
    b = os.environ.get("KAIWEN_MEMORY_BIN", DEFAULT_BIN)
    if not Path(b).exists():
        raise RuntimeError(f"daemon binary not found: {b} (set KAIWEN_MEMORY_BIN)")
    return b


@pytest.fixture
def daemon_factory():
    """Start fresh daemons on demand; ALL are stopped at teardown, even after a failure."""
    started: list[Daemon] = []

    def make() -> Daemon:
        d = Daemon(_binary())
        started.append(d)
        return d.start()

    yield make
    for d in started:
        d.stop()


@pytest.fixture(scope="module")
def daemon():
    d = Daemon(_binary())
    try:
        d.start()
        yield d
    finally:
        d.stop()


@pytest.fixture
def kw(daemon):
    with daemon.client() as c:
        yield c


@pytest.fixture
def ws(kw):
    """A fresh synthetic workspace per test."""
    return kw.admin.create_workspace(f"ws-{time.time_ns()}").id

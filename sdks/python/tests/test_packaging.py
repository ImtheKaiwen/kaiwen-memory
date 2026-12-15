"""Build the wheel and sdist, install the wheel into a FRESH venv and smoke-test it there."""

import hashlib
import json
import subprocess
import sys
import tarfile
import textwrap
import venv
import zipfile
from pathlib import Path

import pytest

pytestmark = pytest.mark.packaging
SDK = Path(__file__).resolve().parents[1]
DIST = SDK / "dist"

SMOKE = textwrap.dedent(
    """
    import json, httpx2, kaiwen_memory as k
    assert k.__version__ == "0.1.0.dev0" and k.SUPPORTED_API == "v1"
    seen = []
    def handler(request):
        seen.append((request.method, request.url.path, request.headers.get("authorization")))
        if request.url.path == "/v1/health":
            return httpx2.Response(200, json={"api_version": "v1", "schema_version": 20, "status": "ok", "version": "0.1.0"})
        if request.method == "PATCH":
            return httpx2.Response(409, json={"error": {"code": "CONFLICT", "message": "stale", "expected_revision": 1, "current_revision": 2}})
        return httpx2.Response(200, json={"items": []})
    with k.KaiwenMemory(port=47311, token="kwn_wheel_smoke", transport=httpx2.MockTransport(handler)) as c:
        assert c.workspaces.list().items == []
        try:
            c.memories.update("ws", "m", expected_revision=1, title="x")
        except k.Conflict as e:
            assert (e.expected_revision, e.current_revision) == (1, 2)
        else:
            raise SystemExit("no Conflict")
        assert "kwn_wheel_smoke" not in repr(c)
    assert seen[0][1] == "/v1/health" and seen[1][2] == "Bearer kwn_wheel_smoke"
    import importlib.resources as r
    assert r.files("kaiwen_memory").joinpath("py.typed").is_file()
    from importlib.metadata import version, requires
    print(json.dumps({"version": version("kaiwen-memory"), "requires": requires("kaiwen-memory")}))
    """
)


def sha256(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def test_build_install_and_smoke(tmp_path):
    for old in DIST.glob("kaiwen_memory-*"):
        old.unlink()
    subprocess.run([sys.executable, "-m", "build", "--outdir", str(DIST), str(SDK)], check=True, capture_output=True, text=True, timeout=600)
    wheel = next(DIST.glob("kaiwen_memory-0.1.0.dev0-*.whl"))
    sdist = next(DIST.glob("kaiwen_memory-0.1.0.dev0.tar.gz"))
    print("WHEEL", wheel.name, sha256(wheel))
    print("SDIST", sdist.name, sha256(sdist))

    names = zipfile.ZipFile(wheel).namelist()
    assert "kaiwen_memory/py.typed" in names and "kaiwen_memory/_generated/GENERATION.json" in names
    assert not any(n.startswith(("tests/", "scripts/")) for n in names)
    assert any(n.endswith("licenses/LICENSE") or n.endswith("LICENSE") for n in names)
    meta = zipfile.ZipFile(wheel).read(next(n for n in names if n.endswith("METADATA"))).decode()
    assert "Version: 0.1.0.dev0" in meta and "Requires-Dist: httpx2" in meta and "pydantic" not in meta.lower()
    with tarfile.open(sdist) as t:
        sn = t.getnames()
    assert any(n.endswith("scripts/generate.py") for n in sn) and any(n.endswith("THIRD-PARTY.md") for n in sn)

    env = tmp_path / "fresh-venv"
    venv.EnvBuilder(with_pip=True).create(env)
    py = env / ("Scripts/python.exe" if sys.platform == "win32" else "bin/python")
    subprocess.run([str(py), "-m", "pip", "install", "--quiet", "--disable-pip-version-check", "-c", str(SDK / "constraints-dev.txt"), str(wheel)], check=True, capture_output=True, text=True, timeout=600)
    out = subprocess.run([str(py), "-I", "-c", SMOKE], check=True, capture_output=True, text=True, cwd=tmp_path, timeout=120)
    info = json.loads(out.stdout.strip().splitlines()[-1])
    assert info["version"] == "0.1.0.dev0"
    # the fresh venv must not have needed the dev tools
    frozen = subprocess.run([str(py), "-m", "pip", "freeze"], capture_output=True, text=True).stdout
    assert "pytest" not in frozen and "pydantic" not in frozen.lower()
    print("FRESH-VENV DEPS", sorted(frozen.split()))

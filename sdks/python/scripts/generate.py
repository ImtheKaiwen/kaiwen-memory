#!/usr/bin/env python3
"""Regenerate (or drift-check) the transport/schema layer from contracts/openapi.json.

    python scripts/generate.py            # rewrite src/kaiwen_memory/_generated
    python scripts/generate.py --check    # regenerate into a temp dir and diff; exit 1 on drift

The generator is openapi-python-client (MIT), installed ONLY in a throwaway tool venv outside
the repository. Point at it with --tool PATH or the KAIWEN_OPC environment variable; the default
is `openapi-python-client` on PATH. The exact generator version used is recorded in
src/kaiwen_memory/_generated/GENERATION.json. Generated files are never edited by hand.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SDK = HERE.parent
REPO = SDK.parent.parent
SPEC = REPO / "contracts" / "openapi.json"
TARGET = SDK / "src" / "kaiwen_memory" / "_generated"


def _tool(arg: str | None) -> str:
    return arg or os.environ.get("KAIWEN_OPC") or shutil.which("openapi-python-client") or "openapi-python-client"


def _run(cmd: list[str]) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def generate_into(out: Path, tool: str) -> None:
    version = _run([tool, "--version"]).strip()
    with tempfile.TemporaryDirectory() as tmp:
        gen = Path(tmp) / "gen"
        # The generator's post-hooks call `ruff` through PATH. Put the generator's own environment
        # first so the pinned ruff from generator.lock.txt formats the output, never a global one.
        resolved = shutil.which(tool) or tool
        env = {**os.environ, "PATH": os.pathsep.join([str(Path(resolved).resolve().parent), os.environ.get("PATH", "")])}
        subprocess.run(
            [tool, "generate", "--path", str(SPEC), "--meta", "none", "--output-path", str(gen), "--overwrite"],
            check=True,
            capture_output=True,
            text=True,
            env=env,
        )
        if out.exists():
            shutil.rmtree(out)
        out.mkdir(parents=True)
        for src in sorted(gen.rglob("*")):
            if src.is_dir() or "__pycache__" in src.parts or ".ruff_cache" in src.parts:
                continue
            dst = out / src.relative_to(gen)
            dst.parent.mkdir(parents=True, exist_ok=True)
            # normalise to LF so the committed tree is identical on every platform
            dst.write_bytes(src.read_bytes().replace(b"\r\n", b"\n"))
    spec = json.loads(SPEC.read_text(encoding="utf-8"))
    (out / "GENERATION.json").write_text(
        json.dumps(
            {
                "generator": version,
                "command": "openapi-python-client generate --path contracts/openapi.json --meta none",
                "openapi_sha256": hashlib.sha256(SPEC.read_bytes().replace(b"\r\n", b"\n")).hexdigest(),
                "contract_version": spec["info"]["version"],
                "note": "generated; do not edit by hand (python scripts/generate.py)",
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
        newline="\n",
    )


def _tree(root: Path) -> dict[str, bytes]:
    return {str(p.relative_to(root)).replace("\\", "/"): p.read_bytes().replace(b"\r\n", b"\n") for p in sorted(root.rglob("*")) if p.is_file() and "__pycache__" not in p.parts and ".ruff_cache" not in p.parts}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--tool")
    args = ap.parse_args()
    tool = _tool(args.tool)
    if not args.check:
        generate_into(TARGET, tool)
        print(f"generated into {TARGET}")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        fresh = Path(tmp) / "_generated"
        generate_into(fresh, tool)
        a, b = _tree(TARGET), _tree(fresh)
    drift = sorted(k for k in a.keys() | b.keys() if a.get(k) != b.get(k))
    if drift:
        print("DRIFT in generated layer:", *drift[:20], sep="\n  ")
        return 1
    print(f"no drift ({len(a)} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())

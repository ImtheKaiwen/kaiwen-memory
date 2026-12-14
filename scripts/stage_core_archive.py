"""Stage an UNSIGNED, INTERNAL core archive of `kaiwen-memory` from an already built binary.

WP-06C.5 distribution foundation. Standard library only; no network, no credentials, nothing is
published, signed or uploaded. The archive is for local clean-environment smoke tests:

    python scripts/stage_core_archive.py --binary target/release/kaiwen-memory.exe --out <dir>

Writes `<out>/kaiwen-memory-<version>-<target>.(zip|tar.gz)`, a `.sha256` file next to it and a
`MANIFEST.json` inside it (version identities, commit, toolchain, per-file SHA-256, and the
statement that it is not a release). Refuses an archive above the size bound.
"""

import argparse
import hashlib
import io
import json
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ["LICENSE", "NOTICE", "README.md", "SECURITY.md", "docs/licensing/THIRD-PARTY.md"]
MAX_BYTES = 100 * 1024 * 1024
# fixed entry times: the same inputs give the same archive bytes
FIXED_TIME = (1980, 1, 1, 0, 0, 0)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def run(cmd: list[str]) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--target", help="target triple (default: the host of rustc)")
    a = ap.parse_args()

    version = json.loads(run([str(a.binary), "version", "--json"]))
    rustc = run(["rustc", "-vV"])
    host = next(l.split(": ", 1)[1] for l in rustc.splitlines() if l.startswith("host: "))
    target = a.target or host
    if a.target and a.target != host:
        print("--target differs from the toolchain host: cross-built archives are not staged here", file=sys.stderr)
        return 1
    commit = run(["git", "-C", str(ROOT), "rev-parse", "HEAD"])
    dirty = bool(run(["git", "-C", str(ROOT), "status", "--porcelain"]))

    exe = "kaiwen-memory.exe" if "windows" in target else "kaiwen-memory"
    files = {exe: a.binary.read_bytes()}
    for d in DOCS:
        files[Path(d).name] = (ROOT / d).read_bytes()
    manifest = {
        "format": "kaiwen-core-archive/1",
        "status": "UNSIGNED INTERNAL STAGING ARTIFACT - not a release, not published, not for distribution",
        "versions": version,
        "target": target,
        "commit": commit,
        "working_tree_dirty": dirty,
        "toolchain": rustc.splitlines()[0],
        "files": {n: {"sha256": sha256(b), "bytes": len(b)} for n, b in sorted(files.items())},
    }
    files["MANIFEST.json"] = (json.dumps(manifest, indent=2) + "\n").encode()

    base = f"kaiwen-memory-{version['product']}-{target}"
    a.out.mkdir(parents=True, exist_ok=True)
    buf = io.BytesIO()
    if "windows" in target:
        name = base + ".zip"
        with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
            for n, b in sorted(files.items()):
                info = zipfile.ZipInfo(f"{base}/{n}", date_time=FIXED_TIME)
                info.compress_type = zipfile.ZIP_DEFLATED
                z.writestr(info, b)
    else:
        name = base + ".tar.gz"
        import gzip
        raw = io.BytesIO()
        with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as t:
            for n, b in sorted(files.items()):
                info = tarfile.TarInfo(f"{base}/{n}")
                info.size = len(b)
                info.mode = 0o755 if n == exe else 0o644
                info.mtime = 0
                t.addfile(info, io.BytesIO(b))
        with gzip.GzipFile(fileobj=buf, mode="wb", mtime=0) as g:
            g.write(raw.getvalue())
    data = buf.getvalue()
    if len(data) > MAX_BYTES:
        print(f"archive is {len(data)} bytes, above the {MAX_BYTES} bound", file=sys.stderr)
        return 1
    (a.out / name).write_bytes(data)
    (a.out / (name + ".sha256")).write_bytes(f"{sha256(data)}  {name}\n".encode())
    print(json.dumps({"archive": str(a.out / name), "bytes": len(data), "sha256": sha256(data),
                      "binary_bytes": len(files[exe]), "commit": commit, "dirty": dirty}))
    return 0


if __name__ == "__main__":
    sys.exit(main())

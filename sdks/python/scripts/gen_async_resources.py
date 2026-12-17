#!/usr/bin/env python3
"""Derive src/kaiwen_memory/aresources.py from resources.py (the unasync step).

    python scripts/gen_async_resources.py          # rewrite
    python scripts/gen_async_resources.py --check  # exit 1 when stale
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

PKG = Path(__file__).resolve().parent.parent / "src" / "kaiwen_memory"


def transform(src: str) -> str:
    out = src
    out = out.replace('"""Resource clients (sync). ``aresources.py`` is derived from this file by\n``scripts/gen_async_resources.py``; edit this file and regenerate, never the async one.\n',
                      '"""Resource clients (async). GENERATED from resources.py by scripts/gen_async_resources.py;\ndo not edit by hand. Every method that talks to the daemon is a coroutine; the ``iter_*``\nmethods return async iterators.\n')
    out = out.replace("from collections.abc import Iterator, Sequence", "from collections.abc import AsyncIterator, Sequence")
    out = out.replace("Iterator[", "AsyncIterator[").replace("AsyncAsyncIterator", "AsyncIterator")
    out = re.sub(r"^    def (?!iter_|__)(\w+)\(", r"    async def \1(", out, flags=re.M)
    out = out.replace("        def fetch(", "        async def fetch(")
    out = re.sub(r"return self\.(list|query)\(", r"return await self.\1(", out)
    out = out.replace("self._t.run(", "await self._t.run(")
    return out


def main() -> int:
    text = transform((PKG / "resources.py").read_text(encoding="utf-8").replace("\r\n", "\n"))
    target = PKG / "aresources.py"
    if "--check" in sys.argv:
        cur = target.read_text(encoding="utf-8").replace("\r\n", "\n") if target.exists() else ""
        if cur != text:
            print("aresources.py is stale: run python scripts/gen_async_resources.py")
            return 1
        print("aresources.py up to date")
        return 0
    target.write_bytes(text.encode("utf-8"))
    print(f"wrote {target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Contract 1.2.0 facts the SDK relies on (mock transport + the canonical catalogue)."""

from __future__ import annotations

import json
from pathlib import Path

import httpx2
import pytest

import kaiwen_memory as kwm
from kaiwen_memory import _catalogue

from helpers import MEMORY, Recorder, json_response, sync_client

pytestmark = pytest.mark.mock

CAT = json.loads((Path(__file__).resolve().parents[3] / "contracts" / "api-catalogue.json").read_text(encoding="utf-8"))


def test_pagination_block_agrees_with_the_table():
    cursor = sorted(k for k, v in _catalogue.OPERATIONS.items() if v[6])
    assert cursor == sorted(CAT["pagination"]["cursor_pages"])
    for op in CAT["pagination"]["unbounded_lists"]:
        assert not _catalogue.OPERATIONS[op][6], op


def test_next_cursor_null_ends_the_walk():
    rec = Recorder(json_response(200, {"items": [MEMORY], "next_cursor": "c1"}), json_response(200, {"items": [MEMORY], "next_cursor": None}))
    with sync_client(rec) as c:
        assert len(list(c.memories.iter_memories("ws_1", max_items=10, page_size=1))) == 2
    assert len(rec.requests) == 2


def test_evidence_kind_is_the_closed_enum():
    rec = Recorder(json_response(200, {}))
    with sync_client(rec) as c, pytest.raises(ValueError):
        c.evidence.add("ws_1", "m1", kind="not_a_kind", reference="r")
    assert not rec.requests

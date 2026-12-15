import pytest

pytestmark = pytest.mark.daemon


def test_smoke(kw, ws):
    assert kw.health().api_version == "v1"
    m = kw.memories.create(ws, "alpha", "alpha content")
    assert m.memory.revision == 1
    assert kw.memories.get(ws, m.memory.id).title == "alpha"

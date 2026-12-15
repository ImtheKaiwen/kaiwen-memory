"""The shared conformance cases, executed through the SDK against a fresh real daemon each."""

import json

import pytest

from conformance_runner import CASES, KNOWN_EXPECT, Failure, Runner, check

pytestmark = [pytest.mark.daemon, pytest.mark.conformance]


def test_all_thirteen_cases_present():
    assert [p.name[:2] for p in CASES] == [f"{i:02d}" for i in range(1, 14)]


@pytest.mark.parametrize("path", CASES, ids=lambda p: p.stem)
def test_case(path, daemon_factory):
    case = json.loads(path.read_text(encoding="utf-8"))
    d = daemon_factory()
    r = Runner(d)
    try:
        assert r.run(case) == len(case["steps"])
    finally:
        r.close()


def test_runner_refuses_unknown_expectations_and_unstated_status():
    with pytest.raises(Failure, match="unknown expectation"):
        check({"expect": {"status": 200, "surprise": 1}}, 200, {}, {}, "t")
    with pytest.raises(Failure, match="must state its status"):
        check({"expect": {}}, 200, {}, {}, "t")
    with pytest.raises(Failure, match="status 500"):
        check({"expect": {"status": 200}}, 500, {}, {}, "t")
    assert "transport" in KNOWN_EXPECT

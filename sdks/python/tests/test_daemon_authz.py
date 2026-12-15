"""Negative authorization tests with synthetic principals against a real daemon."""

import pytest

import kaiwen_memory as kwm

pytestmark = pytest.mark.daemon


@pytest.fixture
def people(daemon, kw, ws):
    other = kw.admin.create_workspace(f"other-{ws[-8:]}").id
    out = {"ws": ws, "other": other}
    for name, kind, grant in [("reader", "user", {"read": True}), ("writer", "user", {"read": True, "write": True}),
                              ("verifier", "user", {"read": True, "write": True, "verify": True}), ("agent", "agent", {"read": True, "write": True})]:
        pid, tok = daemon.principal(f"{name}-{ws[-6:]}", kind, ws, **grant)
        out[name] = daemon.client(token=tok)
    yield out
    for k, v in out.items():
        if hasattr(v, "close"):
            v.close()


def test_read_only_user_can_read_but_not_create_or_change(people, kw):
    ws, reader = people["ws"], people["reader"]
    mid = kw.memories.create(ws, "seed", "seed content").memory.id
    assert reader.memories.get(ws, mid).title == "seed"
    assert reader.memories.list(ws).items
    with pytest.raises(kwm.Forbidden) as ei:
        reader.memories.create(ws, "nope", "x")
    assert ei.value.status == 403 and ei.value.code == "FORBIDDEN"
    with pytest.raises(kwm.Forbidden):
        reader.memories.update(ws, mid, expected_revision=1, title="nope")
    with pytest.raises(kwm.Forbidden):
        reader.memories.archive(ws, mid, expected_revision=1)
    assert kw.memories.get(ws, mid).title == "seed" and len(kw.memories.list(ws).items) == 1


def test_write_user_can_write_but_not_administer(people):
    ws, w = people["ws"], people["writer"]
    mid = w.memories.create(ws, "mine", "c").memory.id
    assert w.memories.update(ws, mid, expected_revision=1, title="mine 2").memory.revision == 2
    with pytest.raises(kwm.Forbidden):
        w.projects.create(ws, "p")  # workspace administration
    with pytest.raises(kwm.Forbidden):
        w.consent.list(ws)
    with pytest.raises(kwm.Forbidden):
        w.evidence.verify(ws, w.evidence.add(ws, mid, kind="user_decision", reference="r").evidence.id, state="verified")  # no verify grant


def test_agent_cannot_verify_evidence(people):
    ws, agent, writer, verifier = people["ws"], people["agent"], people["writer"], people["verifier"]
    mid = writer.memories.create(ws, "memory", "c").memory.id
    ev = writer.evidence.add(ws, mid, kind="agent_assertion", reference="agent-ref")
    with pytest.raises(kwm.Forbidden) as ei:
        agent.evidence.verify(ws, ev.evidence.id, state="verified")
    assert ei.value.code == "FORBIDDEN" and ei.value.status == 403
    # control: a user with the verify grant is allowed, so the refusal above is about the agent
    assert verifier.evidence.verify(ws, ev.evidence.id, state="verified")


def test_only_administrators_create_workspaces(people):
    for who in ("reader", "writer", "verifier", "agent"):
        with pytest.raises(kwm.Forbidden):
            people[who].admin.create_workspace(f"nope-{who}")


def test_other_workspace_is_not_found_not_forbidden(people):
    other = people["other"]
    for who in ("reader", "writer", "agent"):
        with pytest.raises(kwm.NotFound):
            people[who].memories.list(other)
        with pytest.raises(kwm.NotFound):
            people[who].memories.create(other, "x", "y")

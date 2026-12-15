"""Real-daemon tests of the public (sync) client. Synthetic data only; a throwaway vault per module."""

import time

import pytest

import kaiwen_memory as kwm
from kaiwen_memory._transport import raw_call

pytestmark = pytest.mark.daemon


def test_health_me_and_workspaces(daemon, kw):
    h = kw.health()
    assert (h.api_version, h.status) == ("v1", "ok")
    me = kw.me()
    assert me.is_admin and me.name == "owner"
    name = f"w-{time.time_ns()}"
    ws = kw.admin.create_workspace(name)
    assert ws.id in [w.id for w in kw.workspaces.list().items]
    p = kw.projects.create(ws.id, "proj")
    assert [x.name for x in kw.projects.list(ws.id).items] == ["proj"]
    m = kw.memories.create(ws.id, "in project", "x", project_id=p.id)
    assert [x.id for x in kw.memories.list(ws.id, project_id=p.id).items] == [m.memory.id]


def test_memory_lifecycle_with_revisions(kw, ws):
    created = kw.memories.create(ws, "alpha", "alpha content", importance=4, pinned=True)
    mid = created.memory.id
    assert created.replayed is False and created.memory.revision == 1
    got = kw.memories.get(ws, mid)
    assert (got.title, got.revision, got.importance, got.pinned) == ("alpha", 1, 4, True)
    upd = kw.memories.update(ws, mid, expected_revision=1, title="alpha 2")
    assert upd.memory.revision == 2 and upd.memory.title == "alpha 2"
    rev = kw.memories.revert(ws, mid, expected_revision=2, to_revision=1)
    assert rev.memory.revision == 3 and rev.memory.title == "alpha"  # a NEW revision; history kept
    hist = kw.memories.history(ws, mid, include_content=True)
    assert len(hist.items) == 3
    arch = kw.memories.archive(ws, mid, expected_revision=3)
    assert arch.memory.status == "archived"
    assert kw.memories.list(ws).items == []
    assert [m.id for m in kw.memories.list(ws, status="archived").items] == [mid]


def test_stale_revision_is_conflict_with_both_revisions_and_nothing_overwritten(kw, ws):
    mid = kw.memories.create(ws, "alpha", "c").memory.id
    kw.memories.update(ws, mid, expected_revision=1, title="alpha 2")
    with pytest.raises(kwm.Conflict) as ei:
        kw.memories.update(ws, mid, expected_revision=1, title="stale")
    e = ei.value
    assert (e.code, e.status, e.expected_revision, e.current_revision) == ("CONFLICT", 409, 1, 2)
    assert kw.memories.get(ws, mid).title == "alpha 2"


def test_idempotent_replay_and_mismatch(kw, ws):
    a = kw.memories.create(ws, "once", "once content", idempotency_key="sdk-k1")
    b = kw.memories.create(ws, "once", "once content", idempotency_key="sdk-k1")
    assert (a.replayed, b.replayed) == (False, True) and a.memory.id == b.memory.id
    with pytest.raises(kwm.IdempotencyMismatch) as ei:
        kw.memories.create(ws, "other", "x", idempotency_key="sdk-k1")
    assert ei.value.status == 422
    assert len(kw.memories.list(ws).items) == 1
    # without a caller key the SDK still sends a fresh key per logical call: two calls -> two memories
    kw.memories.create(ws, "twice", "t")
    kw.memories.create(ws, "twice", "t")
    assert len(kw.memories.list(ws).items) == 3


def test_pagination_iterator_is_bounded(kw, ws):
    ids = [kw.memories.create(ws, f"p{i}", f"content {i}").memory.id for i in range(5)]
    got = [m.id for m in kw.memories.iter_memories(ws, max_items=100, page_size=2)]
    assert sorted(got) == sorted(ids) and len(got) == 5  # 3 pages of 2,2,1
    assert len(list(kw.memories.iter_memories(ws, max_items=3, page_size=2))) == 3  # the bound wins
    with pytest.raises(ValueError):
        list(kw.memories.iter_memories(ws, max_items=0))
    with pytest.raises(TypeError):
        kw.memories.iter_memories(ws)  # type: ignore[call-arg]  # no unbounded fetch
    page = kw.memories.list(ws, limit=2)
    assert len(page.items) == 2 and page.next_cursor
    with pytest.raises(kwm.InvalidArgument):
        kw.memories.list(ws, limit=0)
    with pytest.raises(kwm.InvalidArgument):
        kw.memories.list(ws, limit=201)


def test_search_and_iterator(kw, ws):
    for i in range(3):
        kw.memories.create(ws, f"needle {i}", "the zyxwvu marker")
    kw.memories.create(ws, "hay", "nothing here")
    hits = list(kw.search.iter_results(ws, "zyxwvu", max_items=10, page_size=2))
    assert len(hits) == 3
    assert len(kw.search.query(ws, "zyxwvu", limit=2).items) == 2


def test_evidence_relations_commits(kw, ws):
    a = kw.memories.create(ws, "a", "a content").memory.id
    b = kw.memories.create(ws, "b", "b content").memory.id
    ev = kw.evidence.add(ws, a, kind="user_decision", reference="synthetic-ref-1")
    assert ev.evidence.reference == "synthetic-ref-1"
    assert len(kw.evidence.list(ws, a).items) == 1
    rel = kw.relations.add(ws, kind="depends_on", src=a, dst=b)
    assert rel.relation.src == a
    assert len(kw.relations.list(ws, memory_id=a).items) == 1
    commits = list(kw.commits.iter_commits(ws, max_items=50, page_size=2))
    assert len(commits) >= 4
    ref = commits[-1].commit.commit_id
    assert kw.commits.show(ws, ref)
    assert kw.commits.diff(ws, ref)
    kw.memories.update(ws, a, expected_revision=1, content="a content 2")
    assert kw.commits.diff_revisions(ws, a, from_revision=1, to_revision=2)


def test_sessions_checkpoints_and_context(kw, ws):
    s = kw.sessions.create(ws, client_type="sdk-test")
    assert kw.sessions.get(ws, s.id).state == "active"
    assert s.id in [x.id for x in kw.sessions.list(ws).items]
    kw.memories.create(ws, "ctx memory", "something about gardening")
    cp = kw.checkpoints.create(ws, session_id=s.id, task="synthetic task", next_action="keep going")
    assert cp.created is True
    assert kw.checkpoints.get(ws, cp.checkpoint.id)
    assert len(kw.checkpoints.list(ws, session_id=s.id).items) == 1
    compiled = kw.context.compile(ws, session_id=s.id, query="gardening")
    assert compiled.context_id and kw.context.receipt(ws, compiled.context_id)
    ended = kw.sessions.end(ws, s.id)
    assert ended.state != "active"


def test_redaction_is_two_explicit_steps(kw, ws):
    m = kw.memories.create(ws, "to erase", "sdkredactmarker").memory.id
    assert len(kw.search.query(ws, "sdkredactmarker").items) == 1  # positive control
    plan = kw.redactions.plan(ws, memory_ids=[m])
    assert m in str(plan.preview.memories) and plan.token not in repr(plan)
    assert kw.memories.get(ws, m).content == "sdkredactmarker"  # planning erased nothing
    kw.redactions.confirm(plan)
    kw.redactions.confirm(plan)  # repeated confirmation is harmless
    assert kw.memories.get(ws, m).content == "[redacted]"
    assert kw.search.query(ws, "sdkredactmarker").items == []
    assert "sdkredactmarker" not in str(kw.memories.history(ws, m, include_content=True))
    with pytest.raises(ValueError):
        kw.redactions.plan(ws)  # nothing selected
    with pytest.raises(ValueError):
        kw.sessions.confirm_purge(plan)  # a redaction plan is not a purge plan


def test_session_purge_is_two_explicit_steps(kw, ws):
    s = kw.sessions.create(ws, client_type="sdk-test", conversation="00112233445566778899aabbccddeeff")
    plan = kw.sessions.plan_purge(ws, s.id)
    assert plan.kind == "session_purge"
    assert kw.sessions.get(ws, s.id)  # still there
    kw.sessions.confirm_purge(plan)


def test_consent_list_grant_revoke(daemon, kw, ws):
    owner, _ = daemon.principal("consent-agent", "agent", ws, read=True, write=True)
    conv = "ffeeddccbbaa99887766554433221100"
    g = kw.consent.grant(ws, principal_id=owner, client="sdk-test", conversation=conv, capture=True, read=True)
    assert g.generation and g.read is True
    assert [(c.client, c.conversation) for c in kw.consent.list(ws).items] == [("sdk-test", conv)]
    r = kw.consent.revoke(ws, principal_id=owner, client="sdk-test", conversation=conv)
    assert r is not None


def test_unknown_resources_are_not_found_and_distinct_from_unavailable(kw, ws):
    with pytest.raises(kwm.NotFound) as ei:
        kw.memories.get(ws, "mem_unknown")
    assert not isinstance(ei.value, kwm.DaemonUnavailable)
    with pytest.raises(kwm.NotFound):
        kw.memories.list("ws_unknown")


def test_invalid_argument_names_the_field(kw, ws):
    with pytest.raises(kwm.InvalidArgument) as ei:
        kw.memories.create(ws, "   ", "x")
    assert ei.value.code == "INVALID_ARGUMENT" and ei.value.status == 400


def test_operation_status_of_unknown_operation(kw, ws):
    me = kw.me().id
    got = kw.operations.status(ws, "00000000000000000000000000000009", principal_id=me, client="sdk-test", conversation="00112233445566778899aabbccddeeff")
    assert got.recorded is False


def test_revoked_credential_is_unauthenticated_at_once(daemon):
    owner = daemon.client()
    pid, tok = daemon.principal("tmp-user", "user")
    with daemon.client(token=tok) as c:
        assert c.me().id == pid
        daemon.raw(daemon.owner_token, "POST", f"/v1/principals/{pid}/revoke")
        with pytest.raises(kwm.Unauthenticated):
            c.me()
    with daemon.client(token="kwn_" + "0" * 64) as c:
        with pytest.raises(kwm.Unauthenticated):
            c.me()
    with kwm.KaiwenMemory(port=daemon.port) as anon, pytest.raises(kwm.Unauthenticated):
        anon.me()
    owner.close()


def test_consent_revoked_gives_consent_not_current_error_object(daemon, ws, kw):
    """The agent write under the MCP operation contract: after revocation -> 403 CONSENT_NOT_CURRENT."""
    conv = "00112233445566778899aabbccddeeff"
    aid, agent = daemon.principal("sdk-agent", "agent", ws, read=True, write=True)
    own = daemon.owner_token
    daemon.raw(own, "PUT", f"/v1/workspaces/{ws}/sharing/providers", {"name": "external", "level": "external"})
    daemon.raw(own, "PUT", f"/v1/workspaces/{ws}/sharing/bindings", {"principal_id": aid, "destination": "external"})
    daemon.raw(own, "PUT", f"/v1/workspaces/{ws}/sharing/defaults", {"principal_id": aid, "privacy": "shareable"})
    with daemon.client(token=agent) as ag:
        sid = ag.sessions.create(ws, client_type="claude-code", conversation=conv).id
    gen = kw.consent.grant(ws, principal_id=aid, client="claude-code", conversation=conv, capture=True, read=True).generation

    def agent_write(op_id, title):
        import json

        header = json.dumps({"id": op_id, "tool": "memory_remember", "client": "claude-code", "conversation": conv, "session_id": sid, "generation": gen})
        with daemon.client(token=agent) as ag:
            return ag._transport.run(raw_call("POST", f"/v1/workspaces/{ws}/memories", headers={"Kaiwen-Operation": header}, json_body={"title": title, "content": "c", "origin_session_id": sid}))

    status, _ = agent_write("00000000000000000000000000000001", "allowed")
    assert status == 201
    kw.consent.revoke(ws, principal_id=aid, client="claude-code", conversation=conv)
    with pytest.raises(kwm.DomainError) as ei:
        agent_write("00000000000000000000000000000002", "refused")
    assert (ei.value.code, ei.value.status) == ("CONSENT_NOT_CURRENT", 403)
    assert [m.title for m in kw.memories.list(ws).items] == ["allowed"]


def test_daemon_stopped_is_daemon_unavailable_not_empty(daemon_factory):
    d = daemon_factory()
    with d.client() as c:
        ws = c.admin.create_workspace("gone").id
        c.memories.create(ws, "m", "c")
        assert len(c.memories.list(ws).items) == 1
        d.cli("stop")
        time.sleep(1.0)
        with pytest.raises(kwm.DaemonUnavailable):
            c.memories.list(ws)
        with pytest.raises(kwm.DaemonUnavailable):
            c.health()
        with pytest.raises(kwm.DaemonUnavailable):
            c.memories.create(ws, "x", "y")  # an idempotent write is retried, then reported as unavailable (never sent)


def test_close_is_idempotent_and_context_manager(daemon):
    c = daemon.client()
    c.close()
    c.close()
    with daemon.client() as c2:
        assert c2.health().status == "ok"

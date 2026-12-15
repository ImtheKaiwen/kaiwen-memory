"""Resource clients (async). GENERATED from resources.py by scripts/gen_async_resources.py;
do not edit by hand. Every method that talks to the daemon is a coroutine; the ``iter_*``
methods return async iterators.

Rules every method follows: the request is built by the generated layer's request builder
(so paths and parameter names come from the contract), executed by the shared transport, and
returned as a generated result model. Mutating methods that the contract marks as honouring
``Idempotency-Key`` take ``idempotency_key=`` (one is generated per logical call otherwise and
reused on every automatic retry). Updates take a mandatory ``expected_revision``; a stale one
raises :class:`~kaiwen_memory.errors.Conflict` and the SDK never retries it with a newer one.
"""

from __future__ import annotations

from collections.abc import AsyncIterator, Sequence
from typing import Any

from ._core import Call, info_for
from ._resource_util import ErasurePlan, _call, _expected, _redact_body, _Resource, _u
from ._generated.api.checkpoints import create_checkpoint as _create_checkpoint
from ._generated.api.checkpoints import get_checkpoint as _get_checkpoint
from ._generated.api.checkpoints import list_checkpoints as _list_checkpoints
from ._generated.api.consent import grant_consent as _grant_consent
from ._generated.api.consent import list_consents as _list_consents
from ._generated.api.consent import operation_status as _operation_status
from ._generated.api.consent import revoke_consent as _revoke_consent
from ._generated.api.context import compile_context as _compile_context
from ._generated.api.context import get_receipt as _get_receipt
from ._generated.api.evidence import add_evidence as _add_evidence
from ._generated.api.evidence import list_evidence as _list_evidence
from ._generated.api.evidence import verify_evidence as _verify_evidence
from ._generated.api.memory import archive_memory as _archive_memory
from ._generated.api.memory import create_memory as _create_memory
from ._generated.api.memory import get_memory as _get_memory
from ._generated.api.memory import list_memories as _list_memories
from ._generated.api.memory import memory_history as _memory_history
from ._generated.api.memory import revert_memory as _revert_memory
from ._generated.api.memory import search as _search
from ._generated.api.memory import update_memory as _update_memory
from ._generated.api.relations import add_relation as _add_relation
from ._generated.api.relations import list_relations as _list_relations
from ._generated.api.sessions import create_session as _create_session
from ._generated.api.sessions import end_session as _end_session
from ._generated.api.sessions import get_session as _get_session
from ._generated.api.sessions import list_sessions as _list_sessions
from ._generated.api.sessions import purge_session as _purge_session
from ._generated.api.sessions import redact as _redact
from ._generated.api.sessions import resume_session as _resume_session
from ._generated.api.version import diff_commit as _diff_commit
from ._generated.api.version import diff_revisions as _diff_revisions
from ._generated.api.version import list_commits as _list_commits
from ._generated.api.version import show_commit as _show_commit
from ._generated.api.workspace import create_project as _create_project
from ._generated.api.workspace import create_workspace as _create_workspace
from ._generated.api.workspace import list_projects as _list_projects
from ._generated.api.workspace import list_workspaces as _list_workspaces
from ._generated.models import (
    ArchiveMemoryRequest,
    CheckpointCreatedDto,
    CheckpointList,
    CheckpointStatusDto,
    CommitDiffDto,
    CommitPageDto,
    CommitSummaryDto,
    CompileRequest,
    CompiledDto,
    ConsentDto,
    ConsentList,
    ConsentRevokedDto,
    CreateCheckpointRequest,
    CreateMemoryRequest,
    CreateProjectRequest,
    CreateSessionRequest,
    CreateWorkspaceRequest,
    EndSessionRequest,
    EvidenceList,
    EvidenceKindDto,
    EvidenceRequest,
    EvidenceWriteResponse,
    GrantConsentRequest,
    HistoryResponse,
    MemoryDto,
    MemoryPageDto,
    MemoryWriteResponse,
    OperationStatusDto,
    ProjectDto,
    ProjectList,
    PurgeDto,
    PurgeRequest,
    ReceiptDto,
    RedactRequest,
    RelationList,
    RelationRequest,
    RelationWriteResponse,
    RevertMemoryRequest,
    RevisionDiffDto,
    RevokeConsentRequest,
    SearchPageDto,
    SearchRequest,
    SessionDto,
    SessionList,
    UpdateMemoryRequest,
    VerifyEvidenceRequest,
    WorkspaceDto,
    WorkspaceList,
)
from ._generated.types import UNSET


class Workspaces(_Resource):
    async def list(self) -> WorkspaceList:
        """Workspaces visible to the principal."""
        return await self._t.run(Call(info_for("list_workspaces"), _list_workspaces._get_kwargs(), WorkspaceList.from_dict))


class Projects(_Resource):
    async def list(self, workspace_id: str) -> ProjectList:
        return await self._t.run(_call("list_projects", _list_projects, ProjectList, workspace_id))

    async def create(self, workspace_id: str, name: str) -> ProjectDto:
        """Create a project (needs workspace administration rights)."""
        return await self._t.run(_call("create_project", _create_project, ProjectDto, workspace_id, body=CreateProjectRequest(name=name)))


class Memories(_Resource):
    async def list(self, workspace_id: str, *, project_id: str | None = None, status: str | None = None, validity: str | None = None, limit: int | None = None, cursor: str | None = None) -> MemoryPageDto:
        """One page, newest first. Follow ``next_cursor`` yourself or use :meth:`iter_memories`."""
        return await self._t.run(_call("list_memories", _list_memories, MemoryPageDto, workspace_id, project_id=_u(project_id), status=_u(status), validity=_u(validity), limit=_u(limit), cursor=_u(cursor)))

    def iter_memories(self, workspace_id: str, *, max_items: int, page_size: int = 50, max_pages: int | None = None, project_id: str | None = None, status: str | None = None, validity: str | None = None) -> AsyncIterator[MemoryDto]:
        """Iterate over memories across pages; ``max_items`` is mandatory (no unbounded fetch)."""

        async def fetch(cursor: str | None, limit: int) -> MemoryPageDto:
            return await self.list(workspace_id, project_id=project_id, status=status, validity=validity, limit=limit, cursor=cursor)

        return self._t.paginate(fetch, max_items=max_items, page_size=page_size, max_pages=max_pages)

    async def get(self, workspace_id: str, memory_id: str) -> MemoryDto:
        return await self._t.run(_call("get_memory", _get_memory, MemoryDto, workspace_id, memory_id))

    async def create(self, workspace_id: str, title: str, content: str | None = None, *, kind: str | None = None, importance: int | None = None, pinned: bool | None = None, project_id: str | None = None, message: str | None = None, origin_session_id: str | None = None, idempotency_key: str | None = None) -> MemoryWriteResponse:
        """Create a memory in one atomic commit. Safe to retry with the same ``idempotency_key``."""
        body = CreateMemoryRequest(title=title, content=_u(content), kind=_u(kind), importance=_u(importance), pinned=_u(pinned), project_id=_u(project_id), message=_u(message), origin_session_id=_u(origin_session_id))
        return await self._t.run(_call("create_memory", _create_memory, MemoryWriteResponse, workspace_id, body=body, idempotency_key=idempotency_key))

    async def update(self, workspace_id: str, memory_id: str, *, expected_revision: int, title: str | None = None, content: str | None = None, kind: str | None = None, importance: int | None = None, pinned: bool | None = None, message: str | None = None, impact_token: str | None = None, idempotency_key: str | None = None) -> MemoryWriteResponse:
        """Update a memory. ``expected_revision`` is mandatory; a stale value raises ``Conflict``."""
        body = UpdateMemoryRequest(expected_revision=_expected(expected_revision), title=_u(title), content=_u(content), kind=_u(kind), importance=_u(importance), pinned=_u(pinned), message=_u(message), impact_token=_u(impact_token))
        return await self._t.run(_call("update_memory", _update_memory, MemoryWriteResponse, workspace_id, memory_id, body=body, idempotency_key=idempotency_key))

    async def archive(self, workspace_id: str, memory_id: str, *, expected_revision: int, message: str | None = None, impact_token: str | None = None, idempotency_key: str | None = None) -> MemoryWriteResponse:
        """Archive (reversible; history is kept). Not an erasure: see ``redactions`` for that."""
        body = ArchiveMemoryRequest(expected_revision=_expected(expected_revision), message=_u(message), impact_token=_u(impact_token))
        return await self._t.run(_call("archive_memory", _archive_memory, MemoryWriteResponse, workspace_id, memory_id, body=body, idempotency_key=idempotency_key))

    async def revert(self, workspace_id: str, memory_id: str, *, expected_revision: int, to_revision: int, message: str | None = None, impact_token: str | None = None, idempotency_key: str | None = None) -> MemoryWriteResponse:
        """Revert to an earlier revision as a NEW revision (history is never rewritten)."""
        body = RevertMemoryRequest(expected_revision=_expected(expected_revision), to_revision=to_revision, message=_u(message), impact_token=_u(impact_token))
        return await self._t.run(_call("revert_memory", _revert_memory, MemoryWriteResponse, workspace_id, memory_id, body=body, idempotency_key=idempotency_key))

    async def history(self, workspace_id: str, memory_id: str, *, include_content: bool = False) -> HistoryResponse:
        return await self._t.run(_call("memory_history", _memory_history, HistoryResponse, workspace_id, memory_id, include_content=include_content if include_content else UNSET))




class Search(_Resource):
    async def query(self, workspace_id: str, query: str, *, project_id: str | None = None, validity: str | None = None, limit: int | None = None, cursor: str | None = None) -> SearchPageDto:
        """One page of lexical results (a read, although it is a POST)."""
        body = SearchRequest(query=query, project_id=_u(project_id), validity=_u(validity), limit=_u(limit), cursor=_u(cursor))
        return await self._t.run(_call("search", _search, SearchPageDto, workspace_id, body=body))

    def iter_results(self, workspace_id: str, query: str, *, max_items: int, page_size: int = 50, max_pages: int | None = None, project_id: str | None = None, validity: str | None = None) -> AsyncIterator[Any]:
        """Iterate over results across pages; ``max_items`` is mandatory."""

        async def fetch(cursor: str | None, limit: int) -> SearchPageDto:
            return await self.query(workspace_id, query, project_id=project_id, validity=validity, limit=limit, cursor=cursor)

        return self._t.paginate(fetch, max_items=max_items, page_size=page_size, max_pages=max_pages)


class Evidence(_Resource):
    async def list(self, workspace_id: str, memory_id: str, *, revision: int | None = None) -> EvidenceList:
        return await self._t.run(_call("list_evidence", _list_evidence, EvidenceList, workspace_id, memory_id, revision=_u(revision)))

    async def add(self, workspace_id: str, memory_id: str, *, kind: EvidenceKindDto | str, reference: str, note: str | None = None, content: str | None = None, digest_sha256: str | None = None, revision: int | None = None, idempotency_key: str | None = None) -> EvidenceWriteResponse:
        body = EvidenceRequest(kind=EvidenceKindDto(kind), reference=reference, note=_u(note), content=_u(content), digest_sha256=_u(digest_sha256), revision=_u(revision))
        return await self._t.run(_call("add_evidence", _add_evidence, EvidenceWriteResponse, workspace_id, memory_id, body=body, idempotency_key=idempotency_key))

    async def verify(self, workspace_id: str, evidence_id: str, *, state: str, note: str | None = None, idempotency_key: str | None = None) -> EvidenceWriteResponse:
        """Record a verification decision. Only a user principal with verify rights may (an agent is refused)."""
        body = VerifyEvidenceRequest(state=state, note=_u(note))
        return await self._t.run(_call("verify_evidence", _verify_evidence, EvidenceWriteResponse, workspace_id, evidence_id, body=body, idempotency_key=idempotency_key))


class Relations(_Resource):
    async def list(self, workspace_id: str, *, memory_id: str | None = None, include_removed: bool = False) -> RelationList:
        return await self._t.run(_call("list_relations", _list_relations, RelationList, workspace_id, memory_id=_u(memory_id), include_removed=include_removed if include_removed else UNSET))

    async def add(self, workspace_id: str, *, kind: str, src: str, dst: str, track: str | None = None, idempotency_key: str | None = None) -> RelationWriteResponse:
        body = RelationRequest(kind=kind, src=src, dst=dst, track=_u(track))
        return await self._t.run(_call("add_relation", _add_relation, RelationWriteResponse, workspace_id, body=body, idempotency_key=idempotency_key))


class Commits(_Resource):
    async def list(self, workspace_id: str, *, memory_id: str | None = None, limit: int | None = None, cursor: str | None = None) -> CommitPageDto:
        return await self._t.run(_call("list_commits", _list_commits, CommitPageDto, workspace_id, memory_id=_u(memory_id), limit=_u(limit), cursor=_u(cursor)))

    def iter_commits(self, workspace_id: str, *, max_items: int, page_size: int = 50, max_pages: int | None = None, memory_id: str | None = None) -> AsyncIterator[Any]:
        async def fetch(cursor: str | None, limit: int) -> CommitPageDto:
            return await self.list(workspace_id, memory_id=memory_id, limit=limit, cursor=cursor)

        return self._t.paginate(fetch, max_items=max_items, page_size=page_size, max_pages=max_pages)

    async def show(self, workspace_id: str, commit_ref: str) -> CommitSummaryDto:
        return await self._t.run(_call("show_commit", _show_commit, CommitSummaryDto, workspace_id, commit_ref))

    async def diff(self, workspace_id: str, commit_ref: str) -> CommitDiffDto:
        return await self._t.run(_call("diff_commit", _diff_commit, CommitDiffDto, workspace_id, commit_ref))

    async def diff_revisions(self, workspace_id: str, memory_id: str, *, from_revision: int | None = None, to_revision: int | None = None) -> RevisionDiffDto:
        return await self._t.run(_call("diff_revisions", _diff_revisions, RevisionDiffDto, workspace_id, memory_id, from_=_u(from_revision), to=_u(to_revision)))


class Sessions(_Resource):
    async def list(self, workspace_id: str, *, limit: int | None = None) -> SessionList:
        return await self._t.run(_call("list_sessions", _list_sessions, SessionList, workspace_id, limit=_u(limit)))

    async def create(self, workspace_id: str, *, client_type: str, conversation: str | None = None, project_id: str | None = None) -> SessionDto:
        body = CreateSessionRequest(client_type=client_type, conversation=_u(conversation), project_id=_u(project_id))
        return await self._t.run(_call("create_session", _create_session, SessionDto, workspace_id, body=body))

    async def get(self, workspace_id: str, session_id: str) -> SessionDto:
        return await self._t.run(_call("get_session", _get_session, SessionDto, workspace_id, session_id))

    async def end(self, workspace_id: str, session_id: str, *, interrupted: bool = False) -> SessionDto:
        return await self._t.run(_call("end_session", _end_session, SessionDto, workspace_id, session_id, body=EndSessionRequest(interrupted=interrupted)))

    async def resume(self, workspace_id: str, session_id: str) -> SessionDto:
        return await self._t.run(_call("resume_session", _resume_session, SessionDto, workspace_id, session_id))

    # Session purge is irreversible: two explicit steps, no one-call convenience.
    async def plan_purge(self, workspace_id: str, session_id: str, *, conversations: Sequence[str] | None = None) -> ErasurePlan:
        """Step 1: preview what purging the session would erase. Erases nothing."""
        selection: dict[str, Any] = {"session_id": session_id, "conversations": list(conversations or [])}
        body = PurgeRequest(dry_run=True, conversations=selection["conversations"])
        preview = await self._t.run(_call("purge_session", _purge_session, PurgeDto, workspace_id, session_id, body=body))
        return ErasurePlan("session_purge", workspace_id, selection, preview, preview.token)

    async def confirm_purge(self, plan: ErasurePlan) -> PurgeDto:
        """Step 2: IRREVERSIBLY erase what ``plan`` previewed. Never retried automatically;
        a lost response is an ``UnknownOutcome`` (a repeated confirmation is harmless)."""
        if plan.kind != "session_purge":
            raise ValueError("this plan is not a session purge plan")
        body = PurgeRequest(dry_run=False, conversations=plan.selection["conversations"], confirm=plan.token)
        return await self._t.run(_call("purge_session", _purge_session, PurgeDto, plan.workspace_id, plan.selection["session_id"], body=body))


class Redactions(_Resource):
    """Irreversible erasure of content. Two explicit steps: ``plan`` then ``confirm``."""

    async def plan(self, workspace_id: str, *, memory_ids: Sequence[str] = (), session_id: str | None = None, conversations: Sequence[str] = (), event_ids: Sequence[str] = (), checkpoint_ids: Sequence[str] = (), tags: Sequence[str] = ()) -> ErasurePlan:
        """Step 1: preview a redaction. Erases nothing."""
        selection: dict[str, Any] = {"memory_ids": list(memory_ids), "session_id": session_id, "conversations": list(conversations), "event_ids": list(event_ids), "checkpoint_ids": list(checkpoint_ids), "tags": list(tags)}
        if not (memory_ids or session_id or conversations or event_ids or checkpoint_ids or tags):
            raise ValueError("select at least one memory, session, conversation, event, checkpoint or tag")
        preview = await self._t.run(_call("redact", _redact, PurgeDto, workspace_id, body=_redact_body(selection, dry_run=True, confirm=None)))
        return ErasurePlan("redaction", workspace_id, selection, preview, preview.token)

    async def confirm(self, plan: ErasurePlan) -> PurgeDto:
        """Step 2: IRREVERSIBLY redact exactly what ``plan`` previewed. Never retried automatically."""
        if plan.kind != "redaction":
            raise ValueError("this plan is not a redaction plan")
        return await self._t.run(_call("redact", _redact, PurgeDto, plan.workspace_id, body=_redact_body(plan.selection, dry_run=False, confirm=plan.token)))




class Checkpoints(_Resource):
    async def list(self, workspace_id: str, *, session_id: str | None = None, project_id: str | None = None, limit: int | None = None, resumable: bool | None = None) -> CheckpointList:
        return await self._t.run(_call("list_checkpoints", _list_checkpoints, CheckpointList, workspace_id, session_id=_u(session_id), project_id=_u(project_id), limit=_u(limit), resumable=_u(resumable)))

    async def create(self, workspace_id: str, *, session_id: str, task: str, next_action: str | None = None, completed: Sequence[str] = (), remaining: Sequence[str] = (), decisions: Sequence[str] = (), blockers: Sequence[str] = ()) -> CheckpointCreatedDto:
        """Create a checkpoint. The contract has no idempotency for this yet: never retried automatically."""
        body = CreateCheckpointRequest(session_id=session_id, task=task, next_action=_u(next_action), completed=list(completed), remaining=list(remaining), decisions=list(decisions), blockers=list(blockers))
        return await self._t.run(_call("create_checkpoint", _create_checkpoint, CheckpointCreatedDto, workspace_id, body=body))

    async def get(self, workspace_id: str, checkpoint_id: str) -> CheckpointStatusDto:
        return await self._t.run(_call("get_checkpoint", _get_checkpoint, CheckpointStatusDto, workspace_id, checkpoint_id))


class Context(_Resource):
    async def compile(self, workspace_id: str, *, session_id: str, query: str | None = None, project_id: str | None = None, budget_tokens: int | None = None, max_bytes: int | None = None, profile: str | None = None, destination: str | None = None) -> CompiledDto:
        """Compile a context bundle with a receipt. Not retried automatically (it records a receipt)."""
        body = CompileRequest(session_id=session_id, query=_u(query), project_id=_u(project_id), budget_tokens=_u(budget_tokens), max_bytes=_u(max_bytes), profile=_u(profile), destination=_u(destination))
        return await self._t.run(_call("compile_context", _compile_context, CompiledDto, workspace_id, body=body))

    async def receipt(self, workspace_id: str, context_id: str) -> ReceiptDto:
        return await self._t.run(_call("get_receipt", _get_receipt, ReceiptDto, workspace_id, context_id))


class Consent(_Resource):
    """Consent for an agent client/conversation (needs workspace administration rights)."""

    async def list(self, workspace_id: str) -> ConsentList:
        return await self._t.run(_call("list_consents", _list_consents, ConsentList, workspace_id))

    async def grant(self, workspace_id: str, *, principal_id: str, client: str, conversation: str, capture: bool, read: bool) -> ConsentDto:
        body = GrantConsentRequest(principal_id=principal_id, client=client, conversation=conversation, capture=capture, read=read)
        return await self._t.run(_call("grant_consent", _grant_consent, ConsentDto, workspace_id, body=body))

    async def revoke(self, workspace_id: str, *, principal_id: str, client: str, conversation: str) -> ConsentRevokedDto:
        body = RevokeConsentRequest(principal_id=principal_id, client=client, conversation=conversation)
        return await self._t.run(_call("revoke_consent", _revoke_consent, ConsentRevokedDto, workspace_id, body=body))


class Operations(_Resource):
    async def status(self, workspace_id: str, operation_id: str, *, principal_id: str, client: str, conversation: str) -> OperationStatusDto:
        """What became of an operation (resolves an unknown outcome of an operation-contract write)."""
        return await self._t.run(_call("operation_status", _operation_status, OperationStatusDto, workspace_id, operation_id, principal_id=principal_id, client_query=client, conversation=conversation))


class Admin(_Resource):
    """Operations that need an administrator principal. Deliberately small and explicit."""

    async def create_workspace(self, name: str) -> WorkspaceDto:
        return await self._t.run(_call("create_workspace", _create_workspace, WorkspaceDto, body=CreateWorkspaceRequest(name=name)))

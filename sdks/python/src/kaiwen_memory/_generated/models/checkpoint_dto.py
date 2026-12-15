from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.memory_ref_dto import MemoryRefDto


T = TypeVar("T", bound="CheckpointDto")


@_attrs_define
class CheckpointDto:
    """
    Attributes:
        blockers (list[str]):
        completed (list[str]):
        created_at (str):
        decisions (list[MemoryRefDto]):
        evidence (list[str]):
        id (str):
        number (int):
        principal_id (str):
        privacy (str):
        references (list[MemoryRefDto]): Every memory revision the summary names, found by the service.
        remaining (list[str]):
        session_id (str):
        session_revision (int):
        task (str):
        trigger (str):
        git_branch (None | str | Unset):
        git_commit (None | str | Unset):
        memory_commit_seq (int | None | Unset): Commit head when the checkpoint was taken; null when it is withheld from
            this caller.
        next_action (None | str | Unset):
        project_id (None | str | Unset):
    """

    blockers: list[str]
    completed: list[str]
    created_at: str
    decisions: list[MemoryRefDto]
    evidence: list[str]
    id: str
    number: int
    principal_id: str
    privacy: str
    references: list[MemoryRefDto]
    remaining: list[str]
    session_id: str
    session_revision: int
    task: str
    trigger: str
    git_branch: None | str | Unset = UNSET
    git_commit: None | str | Unset = UNSET
    memory_commit_seq: int | None | Unset = UNSET
    next_action: None | str | Unset = UNSET
    project_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        blockers = self.blockers

        completed = self.completed

        created_at = self.created_at

        decisions = []
        for decisions_item_data in self.decisions:
            decisions_item = decisions_item_data.to_dict()
            decisions.append(decisions_item)

        evidence = self.evidence

        id = self.id

        number = self.number

        principal_id = self.principal_id

        privacy = self.privacy

        references = []
        for references_item_data in self.references:
            references_item = references_item_data.to_dict()
            references.append(references_item)

        remaining = self.remaining

        session_id = self.session_id

        session_revision = self.session_revision

        task = self.task

        trigger = self.trigger

        git_branch: None | str | Unset
        if isinstance(self.git_branch, Unset):
            git_branch = UNSET
        else:
            git_branch = self.git_branch

        git_commit: None | str | Unset
        if isinstance(self.git_commit, Unset):
            git_commit = UNSET
        else:
            git_commit = self.git_commit

        memory_commit_seq: int | None | Unset
        if isinstance(self.memory_commit_seq, Unset):
            memory_commit_seq = UNSET
        else:
            memory_commit_seq = self.memory_commit_seq

        next_action: None | str | Unset
        if isinstance(self.next_action, Unset):
            next_action = UNSET
        else:
            next_action = self.next_action

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "blockers": blockers,
                "completed": completed,
                "created_at": created_at,
                "decisions": decisions,
                "evidence": evidence,
                "id": id,
                "number": number,
                "principal_id": principal_id,
                "privacy": privacy,
                "references": references,
                "remaining": remaining,
                "session_id": session_id,
                "session_revision": session_revision,
                "task": task,
                "trigger": trigger,
            }
        )
        if git_branch is not UNSET:
            field_dict["git_branch"] = git_branch
        if git_commit is not UNSET:
            field_dict["git_commit"] = git_commit
        if memory_commit_seq is not UNSET:
            field_dict["memory_commit_seq"] = memory_commit_seq
        if next_action is not UNSET:
            field_dict["next_action"] = next_action
        if project_id is not UNSET:
            field_dict["project_id"] = project_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.memory_ref_dto import MemoryRefDto

        d = dict(src_dict)
        blockers = cast(list[str], d.pop("blockers"))

        completed = cast(list[str], d.pop("completed"))

        created_at = d.pop("created_at")

        decisions = []
        _decisions = d.pop("decisions")
        for decisions_item_data in _decisions:
            decisions_item = MemoryRefDto.from_dict(decisions_item_data)

            decisions.append(decisions_item)

        evidence = cast(list[str], d.pop("evidence"))

        id = d.pop("id")

        number = d.pop("number")

        principal_id = d.pop("principal_id")

        privacy = d.pop("privacy")

        references = []
        _references = d.pop("references")
        for references_item_data in _references:
            references_item = MemoryRefDto.from_dict(references_item_data)

            references.append(references_item)

        remaining = cast(list[str], d.pop("remaining"))

        session_id = d.pop("session_id")

        session_revision = d.pop("session_revision")

        task = d.pop("task")

        trigger = d.pop("trigger")

        def _parse_git_branch(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        git_branch = _parse_git_branch(d.pop("git_branch", UNSET))

        def _parse_git_commit(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        git_commit = _parse_git_commit(d.pop("git_commit", UNSET))

        def _parse_memory_commit_seq(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        memory_commit_seq = _parse_memory_commit_seq(d.pop("memory_commit_seq", UNSET))

        def _parse_next_action(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        next_action = _parse_next_action(d.pop("next_action", UNSET))

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        checkpoint_dto = cls(
            blockers=blockers,
            completed=completed,
            created_at=created_at,
            decisions=decisions,
            evidence=evidence,
            id=id,
            number=number,
            principal_id=principal_id,
            privacy=privacy,
            references=references,
            remaining=remaining,
            session_id=session_id,
            session_revision=session_revision,
            task=task,
            trigger=trigger,
            git_branch=git_branch,
            git_commit=git_commit,
            memory_commit_seq=memory_commit_seq,
            next_action=next_action,
            project_id=project_id,
        )

        checkpoint_dto.additional_properties = d
        return checkpoint_dto

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties

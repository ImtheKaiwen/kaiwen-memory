from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.memory_ref_dto import MemoryRefDto


T = TypeVar("T", bound="CreateCheckpointRequest")


@_attrs_define
class CreateCheckpointRequest:
    """
    Attributes:
        session_id (str):
        task (str):
        blockers (list[str] | Unset):
        completed (list[str] | Unset):
        decisions (list[MemoryRefDto] | Unset):
        evidence (list[str] | Unset):
        git_branch (None | str | Unset):
        git_commit (None | str | Unset):
        next_action (None | str | Unset):
        privacy (None | str | Unset):
        remaining (list[str] | Unset):
        trigger (None | str | Unset): `manual` (default), `state_change`, `task_completion`, `periodic`, `compaction`,
            `session_end`.
    """

    session_id: str
    task: str
    blockers: list[str] | Unset = UNSET
    completed: list[str] | Unset = UNSET
    decisions: list[MemoryRefDto] | Unset = UNSET
    evidence: list[str] | Unset = UNSET
    git_branch: None | str | Unset = UNSET
    git_commit: None | str | Unset = UNSET
    next_action: None | str | Unset = UNSET
    privacy: None | str | Unset = UNSET
    remaining: list[str] | Unset = UNSET
    trigger: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        session_id = self.session_id

        task = self.task

        blockers: list[str] | Unset = UNSET
        if not isinstance(self.blockers, Unset):
            blockers = self.blockers

        completed: list[str] | Unset = UNSET
        if not isinstance(self.completed, Unset):
            completed = self.completed

        decisions: list[dict[str, Any]] | Unset = UNSET
        if not isinstance(self.decisions, Unset):
            decisions = []
            for decisions_item_data in self.decisions:
                decisions_item = decisions_item_data.to_dict()
                decisions.append(decisions_item)

        evidence: list[str] | Unset = UNSET
        if not isinstance(self.evidence, Unset):
            evidence = self.evidence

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

        next_action: None | str | Unset
        if isinstance(self.next_action, Unset):
            next_action = UNSET
        else:
            next_action = self.next_action

        privacy: None | str | Unset
        if isinstance(self.privacy, Unset):
            privacy = UNSET
        else:
            privacy = self.privacy

        remaining: list[str] | Unset = UNSET
        if not isinstance(self.remaining, Unset):
            remaining = self.remaining

        trigger: None | str | Unset
        if isinstance(self.trigger, Unset):
            trigger = UNSET
        else:
            trigger = self.trigger

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "session_id": session_id,
                "task": task,
            }
        )
        if blockers is not UNSET:
            field_dict["blockers"] = blockers
        if completed is not UNSET:
            field_dict["completed"] = completed
        if decisions is not UNSET:
            field_dict["decisions"] = decisions
        if evidence is not UNSET:
            field_dict["evidence"] = evidence
        if git_branch is not UNSET:
            field_dict["git_branch"] = git_branch
        if git_commit is not UNSET:
            field_dict["git_commit"] = git_commit
        if next_action is not UNSET:
            field_dict["next_action"] = next_action
        if privacy is not UNSET:
            field_dict["privacy"] = privacy
        if remaining is not UNSET:
            field_dict["remaining"] = remaining
        if trigger is not UNSET:
            field_dict["trigger"] = trigger

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.memory_ref_dto import MemoryRefDto

        d = dict(src_dict)
        session_id = d.pop("session_id")

        task = d.pop("task")

        blockers = cast(list[str], d.pop("blockers", UNSET))

        completed = cast(list[str], d.pop("completed", UNSET))

        _decisions = d.pop("decisions", UNSET)
        decisions: list[MemoryRefDto] | Unset = UNSET
        if _decisions is not UNSET:
            decisions = []
            for decisions_item_data in _decisions:
                decisions_item = MemoryRefDto.from_dict(decisions_item_data)

                decisions.append(decisions_item)

        evidence = cast(list[str], d.pop("evidence", UNSET))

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

        def _parse_next_action(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        next_action = _parse_next_action(d.pop("next_action", UNSET))

        def _parse_privacy(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        privacy = _parse_privacy(d.pop("privacy", UNSET))

        remaining = cast(list[str], d.pop("remaining", UNSET))

        def _parse_trigger(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        trigger = _parse_trigger(d.pop("trigger", UNSET))

        create_checkpoint_request = cls(
            session_id=session_id,
            task=task,
            blockers=blockers,
            completed=completed,
            decisions=decisions,
            evidence=evidence,
            git_branch=git_branch,
            git_commit=git_commit,
            next_action=next_action,
            privacy=privacy,
            remaining=remaining,
            trigger=trigger,
        )

        return create_checkpoint_request

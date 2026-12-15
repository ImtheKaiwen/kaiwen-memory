from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.evidence_dto import EvidenceDto


T = TypeVar("T", bound="CreateMemoryRequest")


@_attrs_define
class CreateMemoryRequest:
    """
    Attributes:
        title (str):
        content (str | Unset):
        evidence (list[EvidenceDto] | Unset):
        importance (int | None | Unset): 0-100, default 50. Importance is a retrieval hint, not trust.
        kind (None | str | Unset): `decision`, `preference`, `observation`, `proposal`, `verified_result`, `note`,
            `reference`. Default: `note` for users, `observation` for agents.
        message (None | str | Unset): Commit message.
        origin_session_id (None | str | Unset): The caller's own session; links the record to its latest user message.
        pinned (bool | None | Unset):
        project_id (None | str | Unset):
        valid_from (None | str | Unset): RFC 3339 UTC.
        valid_to (None | str | Unset):
        verification (None | str | Unset): `unverified` (default) or `user_confirmed` (users with the verify permission
            only).
    """

    title: str
    content: str | Unset = UNSET
    evidence: list[EvidenceDto] | Unset = UNSET
    importance: int | None | Unset = UNSET
    kind: None | str | Unset = UNSET
    message: None | str | Unset = UNSET
    origin_session_id: None | str | Unset = UNSET
    pinned: bool | None | Unset = UNSET
    project_id: None | str | Unset = UNSET
    valid_from: None | str | Unset = UNSET
    valid_to: None | str | Unset = UNSET
    verification: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        title = self.title

        content = self.content

        evidence: list[dict[str, Any]] | Unset = UNSET
        if not isinstance(self.evidence, Unset):
            evidence = []
            for evidence_item_data in self.evidence:
                evidence_item = evidence_item_data.to_dict()
                evidence.append(evidence_item)

        importance: int | None | Unset
        if isinstance(self.importance, Unset):
            importance = UNSET
        else:
            importance = self.importance

        kind: None | str | Unset
        if isinstance(self.kind, Unset):
            kind = UNSET
        else:
            kind = self.kind

        message: None | str | Unset
        if isinstance(self.message, Unset):
            message = UNSET
        else:
            message = self.message

        origin_session_id: None | str | Unset
        if isinstance(self.origin_session_id, Unset):
            origin_session_id = UNSET
        else:
            origin_session_id = self.origin_session_id

        pinned: bool | None | Unset
        if isinstance(self.pinned, Unset):
            pinned = UNSET
        else:
            pinned = self.pinned

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        valid_from: None | str | Unset
        if isinstance(self.valid_from, Unset):
            valid_from = UNSET
        else:
            valid_from = self.valid_from

        valid_to: None | str | Unset
        if isinstance(self.valid_to, Unset):
            valid_to = UNSET
        else:
            valid_to = self.valid_to

        verification: None | str | Unset
        if isinstance(self.verification, Unset):
            verification = UNSET
        else:
            verification = self.verification

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "title": title,
            }
        )
        if content is not UNSET:
            field_dict["content"] = content
        if evidence is not UNSET:
            field_dict["evidence"] = evidence
        if importance is not UNSET:
            field_dict["importance"] = importance
        if kind is not UNSET:
            field_dict["kind"] = kind
        if message is not UNSET:
            field_dict["message"] = message
        if origin_session_id is not UNSET:
            field_dict["origin_session_id"] = origin_session_id
        if pinned is not UNSET:
            field_dict["pinned"] = pinned
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if valid_from is not UNSET:
            field_dict["valid_from"] = valid_from
        if valid_to is not UNSET:
            field_dict["valid_to"] = valid_to
        if verification is not UNSET:
            field_dict["verification"] = verification

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.evidence_dto import EvidenceDto

        d = dict(src_dict)
        title = d.pop("title")

        content = d.pop("content", UNSET)

        _evidence = d.pop("evidence", UNSET)
        evidence: list[EvidenceDto] | Unset = UNSET
        if _evidence is not UNSET:
            evidence = []
            for evidence_item_data in _evidence:
                evidence_item = EvidenceDto.from_dict(evidence_item_data)

                evidence.append(evidence_item)

        def _parse_importance(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        importance = _parse_importance(d.pop("importance", UNSET))

        def _parse_kind(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        kind = _parse_kind(d.pop("kind", UNSET))

        def _parse_message(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        message = _parse_message(d.pop("message", UNSET))

        def _parse_origin_session_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        origin_session_id = _parse_origin_session_id(d.pop("origin_session_id", UNSET))

        def _parse_pinned(data: object) -> bool | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(bool | None | Unset, data)

        pinned = _parse_pinned(d.pop("pinned", UNSET))

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        def _parse_valid_from(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        valid_from = _parse_valid_from(d.pop("valid_from", UNSET))

        def _parse_valid_to(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        valid_to = _parse_valid_to(d.pop("valid_to", UNSET))

        def _parse_verification(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        verification = _parse_verification(d.pop("verification", UNSET))

        create_memory_request = cls(
            title=title,
            content=content,
            evidence=evidence,
            importance=importance,
            kind=kind,
            message=message,
            origin_session_id=origin_session_id,
            pinned=pinned,
            project_id=project_id,
            valid_from=valid_from,
            valid_to=valid_to,
            verification=verification,
        )

        return create_memory_request

from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.commit_dto import CommitDto
    from ..models.evidence_dto import EvidenceDto


T = TypeVar("T", bound="RevisionDto")


@_attrs_define
class RevisionDto:
    """
    Attributes:
        commit (CommitDto):
        content (str): Empty unless `include_content=true`.
        content_sha256 (str):
        evidence (list[EvidenceDto]):
        importance (int):
        kind (str):
        op (str): `create`, `update` or `archive`.
        pinned (bool):
        revision (int):
        revision_author_kind (str): Who wrote this revision; `source_kind` is who originally asserted the memory.
        source_kind (str):
        status (str):
        title (str):
        verification (str):
        before_revision (int | None | Unset):
        project_id (None | str | Unset):
        valid_from (None | str | Unset):
        valid_to (None | str | Unset):
    """

    commit: CommitDto
    content: str
    content_sha256: str
    evidence: list[EvidenceDto]
    importance: int
    kind: str
    op: str
    pinned: bool
    revision: int
    revision_author_kind: str
    source_kind: str
    status: str
    title: str
    verification: str
    before_revision: int | None | Unset = UNSET
    project_id: None | str | Unset = UNSET
    valid_from: None | str | Unset = UNSET
    valid_to: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        commit = self.commit.to_dict()

        content = self.content

        content_sha256 = self.content_sha256

        evidence = []
        for evidence_item_data in self.evidence:
            evidence_item = evidence_item_data.to_dict()
            evidence.append(evidence_item)

        importance = self.importance

        kind = self.kind

        op = self.op

        pinned = self.pinned

        revision = self.revision

        revision_author_kind = self.revision_author_kind

        source_kind = self.source_kind

        status = self.status

        title = self.title

        verification = self.verification

        before_revision: int | None | Unset
        if isinstance(self.before_revision, Unset):
            before_revision = UNSET
        else:
            before_revision = self.before_revision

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

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "commit": commit,
                "content": content,
                "content_sha256": content_sha256,
                "evidence": evidence,
                "importance": importance,
                "kind": kind,
                "op": op,
                "pinned": pinned,
                "revision": revision,
                "revision_author_kind": revision_author_kind,
                "source_kind": source_kind,
                "status": status,
                "title": title,
                "verification": verification,
            }
        )
        if before_revision is not UNSET:
            field_dict["before_revision"] = before_revision
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if valid_from is not UNSET:
            field_dict["valid_from"] = valid_from
        if valid_to is not UNSET:
            field_dict["valid_to"] = valid_to

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_dto import CommitDto
        from ..models.evidence_dto import EvidenceDto

        d = dict(src_dict)
        commit = CommitDto.from_dict(d.pop("commit"))

        content = d.pop("content")

        content_sha256 = d.pop("content_sha256")

        evidence = []
        _evidence = d.pop("evidence")
        for evidence_item_data in _evidence:
            evidence_item = EvidenceDto.from_dict(evidence_item_data)

            evidence.append(evidence_item)

        importance = d.pop("importance")

        kind = d.pop("kind")

        op = d.pop("op")

        pinned = d.pop("pinned")

        revision = d.pop("revision")

        revision_author_kind = d.pop("revision_author_kind")

        source_kind = d.pop("source_kind")

        status = d.pop("status")

        title = d.pop("title")

        verification = d.pop("verification")

        def _parse_before_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        before_revision = _parse_before_revision(d.pop("before_revision", UNSET))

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

        revision_dto = cls(
            commit=commit,
            content=content,
            content_sha256=content_sha256,
            evidence=evidence,
            importance=importance,
            kind=kind,
            op=op,
            pinned=pinned,
            revision=revision,
            revision_author_kind=revision_author_kind,
            source_kind=source_kind,
            status=status,
            title=title,
            verification=verification,
            before_revision=before_revision,
            project_id=project_id,
            valid_from=valid_from,
            valid_to=valid_to,
        )

        revision_dto.additional_properties = d
        return revision_dto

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

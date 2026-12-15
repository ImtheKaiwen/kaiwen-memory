from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.dependency_review_dto import DependencyReviewDto
    from ..models.evidence_dto import EvidenceDto
    from ..models.evidence_summary_dto import EvidenceSummaryDto
    from ..models.validity_mark_dto import ValidityMarkDto


T = TypeVar("T", bound="MemoryDto")


@_attrs_define
class MemoryDto:
    """
    Attributes:
        author (str):
        commit_id (str):
        content (str):
        content_sha256 (str):
        created_at (str):
        evidence (list[EvidenceDto]):
        id (str):
        importance (int):
        kind (str):
        pinned (bool):
        revision (int): Current revision number, starting at 1.
        revision_author_kind (str): Who wrote this revision; `source_kind` is who originally asserted the memory.
        source_kind (str): Who asserted this: `user` or `agent`.
        status (str): `active` or `archived`.
        title (str):
        updated_at (str):
        validity (str): Derived validity: `current`, `needs_review`, `disputed` or `superseded`. Independent of
            `status` (lifecycle) and `verification` (trust).
        verification (str): `unverified`, `user_confirmed`, `tool_verified` (reserved).
        workspace_id (str):
        dependency_review (DependencyReviewDto | None | Unset):
        evidence_summary (EvidenceSummaryDto | Unset):
        project_id (None | str | Unset):
        valid_from (None | str | Unset):
        valid_to (None | str | Unset):
        validity_marks (list[ValidityMarkDto] | Unset): Active validity marks explaining a non-current validity.
    """

    author: str
    commit_id: str
    content: str
    content_sha256: str
    created_at: str
    evidence: list[EvidenceDto]
    id: str
    importance: int
    kind: str
    pinned: bool
    revision: int
    revision_author_kind: str
    source_kind: str
    status: str
    title: str
    updated_at: str
    validity: str
    verification: str
    workspace_id: str
    dependency_review: DependencyReviewDto | None | Unset = UNSET
    evidence_summary: EvidenceSummaryDto | Unset = UNSET
    project_id: None | str | Unset = UNSET
    valid_from: None | str | Unset = UNSET
    valid_to: None | str | Unset = UNSET
    validity_marks: list[ValidityMarkDto] | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.dependency_review_dto import DependencyReviewDto

        author = self.author

        commit_id = self.commit_id

        content = self.content

        content_sha256 = self.content_sha256

        created_at = self.created_at

        evidence = []
        for evidence_item_data in self.evidence:
            evidence_item = evidence_item_data.to_dict()
            evidence.append(evidence_item)

        id = self.id

        importance = self.importance

        kind = self.kind

        pinned = self.pinned

        revision = self.revision

        revision_author_kind = self.revision_author_kind

        source_kind = self.source_kind

        status = self.status

        title = self.title

        updated_at = self.updated_at

        validity = self.validity

        verification = self.verification

        workspace_id = self.workspace_id

        dependency_review: dict[str, Any] | None | Unset
        if isinstance(self.dependency_review, Unset):
            dependency_review = UNSET
        elif isinstance(self.dependency_review, DependencyReviewDto):
            dependency_review = self.dependency_review.to_dict()
        else:
            dependency_review = self.dependency_review

        evidence_summary: dict[str, Any] | Unset = UNSET
        if not isinstance(self.evidence_summary, Unset):
            evidence_summary = self.evidence_summary.to_dict()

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

        validity_marks: list[dict[str, Any]] | Unset = UNSET
        if not isinstance(self.validity_marks, Unset):
            validity_marks = []
            for validity_marks_item_data in self.validity_marks:
                validity_marks_item = validity_marks_item_data.to_dict()
                validity_marks.append(validity_marks_item)

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "author": author,
                "commit_id": commit_id,
                "content": content,
                "content_sha256": content_sha256,
                "created_at": created_at,
                "evidence": evidence,
                "id": id,
                "importance": importance,
                "kind": kind,
                "pinned": pinned,
                "revision": revision,
                "revision_author_kind": revision_author_kind,
                "source_kind": source_kind,
                "status": status,
                "title": title,
                "updated_at": updated_at,
                "validity": validity,
                "verification": verification,
                "workspace_id": workspace_id,
            }
        )
        if dependency_review is not UNSET:
            field_dict["dependency_review"] = dependency_review
        if evidence_summary is not UNSET:
            field_dict["evidence_summary"] = evidence_summary
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if valid_from is not UNSET:
            field_dict["valid_from"] = valid_from
        if valid_to is not UNSET:
            field_dict["valid_to"] = valid_to
        if validity_marks is not UNSET:
            field_dict["validity_marks"] = validity_marks

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.dependency_review_dto import DependencyReviewDto
        from ..models.evidence_dto import EvidenceDto
        from ..models.evidence_summary_dto import EvidenceSummaryDto
        from ..models.validity_mark_dto import ValidityMarkDto

        d = dict(src_dict)
        author = d.pop("author")

        commit_id = d.pop("commit_id")

        content = d.pop("content")

        content_sha256 = d.pop("content_sha256")

        created_at = d.pop("created_at")

        evidence = []
        _evidence = d.pop("evidence")
        for evidence_item_data in _evidence:
            evidence_item = EvidenceDto.from_dict(evidence_item_data)

            evidence.append(evidence_item)

        id = d.pop("id")

        importance = d.pop("importance")

        kind = d.pop("kind")

        pinned = d.pop("pinned")

        revision = d.pop("revision")

        revision_author_kind = d.pop("revision_author_kind")

        source_kind = d.pop("source_kind")

        status = d.pop("status")

        title = d.pop("title")

        updated_at = d.pop("updated_at")

        validity = d.pop("validity")

        verification = d.pop("verification")

        workspace_id = d.pop("workspace_id")

        def _parse_dependency_review(
            data: object,
        ) -> DependencyReviewDto | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                dependency_review_type_1 = DependencyReviewDto.from_dict(data)

                return dependency_review_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(DependencyReviewDto | None | Unset, data)

        dependency_review = _parse_dependency_review(d.pop("dependency_review", UNSET))

        _evidence_summary = d.pop("evidence_summary", UNSET)
        evidence_summary: EvidenceSummaryDto | Unset
        if isinstance(_evidence_summary, Unset):
            evidence_summary = UNSET
        else:
            evidence_summary = EvidenceSummaryDto.from_dict(_evidence_summary)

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

        _validity_marks = d.pop("validity_marks", UNSET)
        validity_marks: list[ValidityMarkDto] | Unset = UNSET
        if _validity_marks is not UNSET:
            validity_marks = []
            for validity_marks_item_data in _validity_marks:
                validity_marks_item = ValidityMarkDto.from_dict(
                    validity_marks_item_data
                )

                validity_marks.append(validity_marks_item)

        memory_dto = cls(
            author=author,
            commit_id=commit_id,
            content=content,
            content_sha256=content_sha256,
            created_at=created_at,
            evidence=evidence,
            id=id,
            importance=importance,
            kind=kind,
            pinned=pinned,
            revision=revision,
            revision_author_kind=revision_author_kind,
            source_kind=source_kind,
            status=status,
            title=title,
            updated_at=updated_at,
            validity=validity,
            verification=verification,
            workspace_id=workspace_id,
            dependency_review=dependency_review,
            evidence_summary=evidence_summary,
            project_id=project_id,
            valid_from=valid_from,
            valid_to=valid_to,
            validity_marks=validity_marks,
        )

        memory_dto.additional_properties = d
        return memory_dto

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

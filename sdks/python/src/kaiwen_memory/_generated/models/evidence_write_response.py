from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.commit_dto import CommitDto
    from ..models.evidence_record_dto import EvidenceRecordDto
    from ..models.validity_change_dto import ValidityChangeDto


T = TypeVar("T", bound="EvidenceWriteResponse")


@_attrs_define
class EvidenceWriteResponse:
    """
    Attributes:
        evidence (EvidenceRecordDto):
        replayed (bool):
        validity_changes (list[ValidityChangeDto]):
        commit (CommitDto | None | Unset):
    """

    evidence: EvidenceRecordDto
    replayed: bool
    validity_changes: list[ValidityChangeDto]
    commit: CommitDto | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.commit_dto import CommitDto

        evidence = self.evidence.to_dict()

        replayed = self.replayed

        validity_changes = []
        for validity_changes_item_data in self.validity_changes:
            validity_changes_item = validity_changes_item_data.to_dict()
            validity_changes.append(validity_changes_item)

        commit: dict[str, Any] | None | Unset
        if isinstance(self.commit, Unset):
            commit = UNSET
        elif isinstance(self.commit, CommitDto):
            commit = self.commit.to_dict()
        else:
            commit = self.commit

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "evidence": evidence,
                "replayed": replayed,
                "validity_changes": validity_changes,
            }
        )
        if commit is not UNSET:
            field_dict["commit"] = commit

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_dto import CommitDto
        from ..models.evidence_record_dto import EvidenceRecordDto
        from ..models.validity_change_dto import ValidityChangeDto

        d = dict(src_dict)
        evidence = EvidenceRecordDto.from_dict(d.pop("evidence"))

        replayed = d.pop("replayed")

        validity_changes = []
        _validity_changes = d.pop("validity_changes")
        for validity_changes_item_data in _validity_changes:
            validity_changes_item = ValidityChangeDto.from_dict(
                validity_changes_item_data
            )

            validity_changes.append(validity_changes_item)

        def _parse_commit(data: object) -> CommitDto | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                commit_type_1 = CommitDto.from_dict(data)

                return commit_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(CommitDto | None | Unset, data)

        commit = _parse_commit(d.pop("commit", UNSET))

        evidence_write_response = cls(
            evidence=evidence,
            replayed=replayed,
            validity_changes=validity_changes,
            commit=commit,
        )

        evidence_write_response.additional_properties = d
        return evidence_write_response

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

from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.commit_dto import CommitDto
    from ..models.memory_dto import MemoryDto
    from ..models.validity_change_dto import ValidityChangeDto


T = TypeVar("T", bound="MemoryWriteResponse")


@_attrs_define
class MemoryWriteResponse:
    """
    Attributes:
        memory (MemoryDto):
        replayed (bool): True when this is the stored result of an earlier request with the same idempotency key.
        commit (CommitDto | None | Unset):
        validity_changes (list[ValidityChangeDto] | Unset): Validity transitions the dependency engine made in the same
            commit.
    """

    memory: MemoryDto
    replayed: bool
    commit: CommitDto | None | Unset = UNSET
    validity_changes: list[ValidityChangeDto] | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.commit_dto import CommitDto

        memory = self.memory.to_dict()

        replayed = self.replayed

        commit: dict[str, Any] | None | Unset
        if isinstance(self.commit, Unset):
            commit = UNSET
        elif isinstance(self.commit, CommitDto):
            commit = self.commit.to_dict()
        else:
            commit = self.commit

        validity_changes: list[dict[str, Any]] | Unset = UNSET
        if not isinstance(self.validity_changes, Unset):
            validity_changes = []
            for validity_changes_item_data in self.validity_changes:
                validity_changes_item = validity_changes_item_data.to_dict()
                validity_changes.append(validity_changes_item)

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "memory": memory,
                "replayed": replayed,
            }
        )
        if commit is not UNSET:
            field_dict["commit"] = commit
        if validity_changes is not UNSET:
            field_dict["validity_changes"] = validity_changes

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_dto import CommitDto
        from ..models.memory_dto import MemoryDto
        from ..models.validity_change_dto import ValidityChangeDto

        d = dict(src_dict)
        memory = MemoryDto.from_dict(d.pop("memory"))

        replayed = d.pop("replayed")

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

        _validity_changes = d.pop("validity_changes", UNSET)
        validity_changes: list[ValidityChangeDto] | Unset = UNSET
        if _validity_changes is not UNSET:
            validity_changes = []
            for validity_changes_item_data in _validity_changes:
                validity_changes_item = ValidityChangeDto.from_dict(
                    validity_changes_item_data
                )

                validity_changes.append(validity_changes_item)

        memory_write_response = cls(
            memory=memory,
            replayed=replayed,
            commit=commit,
            validity_changes=validity_changes,
        )

        memory_write_response.additional_properties = d
        return memory_write_response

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

from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.commit_dto import CommitDto
    from ..models.memory_dto import MemoryDto
    from ..models.validity_change_dto import ValidityChangeDto


T = TypeVar("T", bound="CommitResultDto")


@_attrs_define
class CommitResultDto:
    """
    Attributes:
        commit (CommitDto):
        memories (list[MemoryDto]):
        replayed (bool):
        validity_changes (list[ValidityChangeDto]):
    """

    commit: CommitDto
    memories: list[MemoryDto]
    replayed: bool
    validity_changes: list[ValidityChangeDto]
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        commit = self.commit.to_dict()

        memories = []
        for memories_item_data in self.memories:
            memories_item = memories_item_data.to_dict()
            memories.append(memories_item)

        replayed = self.replayed

        validity_changes = []
        for validity_changes_item_data in self.validity_changes:
            validity_changes_item = validity_changes_item_data.to_dict()
            validity_changes.append(validity_changes_item)

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "commit": commit,
                "memories": memories,
                "replayed": replayed,
                "validity_changes": validity_changes,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_dto import CommitDto
        from ..models.memory_dto import MemoryDto
        from ..models.validity_change_dto import ValidityChangeDto

        d = dict(src_dict)
        commit = CommitDto.from_dict(d.pop("commit"))

        memories = []
        _memories = d.pop("memories")
        for memories_item_data in _memories:
            memories_item = MemoryDto.from_dict(memories_item_data)

            memories.append(memories_item)

        replayed = d.pop("replayed")

        validity_changes = []
        _validity_changes = d.pop("validity_changes")
        for validity_changes_item_data in _validity_changes:
            validity_changes_item = ValidityChangeDto.from_dict(
                validity_changes_item_data
            )

            validity_changes.append(validity_changes_item)

        commit_result_dto = cls(
            commit=commit,
            memories=memories,
            replayed=replayed,
            validity_changes=validity_changes,
        )

        commit_result_dto.additional_properties = d
        return commit_result_dto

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

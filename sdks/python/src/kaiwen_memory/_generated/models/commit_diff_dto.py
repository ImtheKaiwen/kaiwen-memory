from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.commit_summary_dto import CommitSummaryDto
    from ..models.memory_diff_dto import MemoryDiffDto


T = TypeVar("T", bound="CommitDiffDto")


@_attrs_define
class CommitDiffDto:
    """
    Attributes:
        commit (CommitSummaryDto):
        memories (list[MemoryDiffDto]):
    """

    commit: CommitSummaryDto
    memories: list[MemoryDiffDto]
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        commit = self.commit.to_dict()

        memories = []
        for memories_item_data in self.memories:
            memories_item = memories_item_data.to_dict()
            memories.append(memories_item)

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "commit": commit,
                "memories": memories,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_summary_dto import CommitSummaryDto
        from ..models.memory_diff_dto import MemoryDiffDto

        d = dict(src_dict)
        commit = CommitSummaryDto.from_dict(d.pop("commit"))

        memories = []
        _memories = d.pop("memories")
        for memories_item_data in _memories:
            memories_item = MemoryDiffDto.from_dict(memories_item_data)

            memories.append(memories_item)

        commit_diff_dto = cls(
            commit=commit,
            memories=memories,
        )

        commit_diff_dto.additional_properties = d
        return commit_diff_dto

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

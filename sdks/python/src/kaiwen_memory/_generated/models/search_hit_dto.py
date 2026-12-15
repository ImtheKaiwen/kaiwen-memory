from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.memory_dto import MemoryDto


T = TypeVar("T", bound="SearchHitDto")


@_attrs_define
class SearchHitDto:
    """
    Attributes:
        memory (MemoryDto):
        score (float): BM25 relevance, higher is more relevant. Relevance is NOT trust: see `verification`.
    """

    memory: MemoryDto
    score: float
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        memory = self.memory.to_dict()

        score = self.score

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "memory": memory,
                "score": score,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.memory_dto import MemoryDto

        d = dict(src_dict)
        memory = MemoryDto.from_dict(d.pop("memory"))

        score = d.pop("score")

        search_hit_dto = cls(
            memory=memory,
            score=score,
        )

        search_hit_dto.additional_properties = d
        return search_hit_dto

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

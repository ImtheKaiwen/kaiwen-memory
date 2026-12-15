from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="ReviewDependentDto")


@_attrs_define
class ReviewDependentDto:
    """
    Attributes:
        depth (int): 1 is a direct dependent.
        memory_id (str):
        relation (str): `depends_on` or `derived_from`.
        validity (str): Always `needs_review`.
    """

    depth: int
    memory_id: str
    relation: str
    validity: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        depth = self.depth

        memory_id = self.memory_id

        relation = self.relation

        validity = self.validity

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "depth": depth,
                "memory_id": memory_id,
                "relation": relation,
                "validity": validity,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        depth = d.pop("depth")

        memory_id = d.pop("memory_id")

        relation = d.pop("relation")

        validity = d.pop("validity")

        review_dependent_dto = cls(
            depth=depth,
            memory_id=memory_id,
            relation=relation,
            validity=validity,
        )

        review_dependent_dto.additional_properties = d
        return review_dependent_dto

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

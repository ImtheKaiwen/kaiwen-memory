from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.exclusion_dto import ExclusionDto


T = TypeVar("T", bound="DeltaDto")


@_attrs_define
class DeltaDto:
    """
    Attributes:
        added (list[str]):
        changed_dependencies (list[str]):
        invalidated (list[ExclusionDto]):
        no_longer_selected (list[str]):
        updated (list[str]):
    """

    added: list[str]
    changed_dependencies: list[str]
    invalidated: list[ExclusionDto]
    no_longer_selected: list[str]
    updated: list[str]
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        added = self.added

        changed_dependencies = self.changed_dependencies

        invalidated = []
        for invalidated_item_data in self.invalidated:
            invalidated_item = invalidated_item_data.to_dict()
            invalidated.append(invalidated_item)

        no_longer_selected = self.no_longer_selected

        updated = self.updated

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "added": added,
                "changed_dependencies": changed_dependencies,
                "invalidated": invalidated,
                "no_longer_selected": no_longer_selected,
                "updated": updated,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.exclusion_dto import ExclusionDto

        d = dict(src_dict)
        added = cast(list[str], d.pop("added"))

        changed_dependencies = cast(list[str], d.pop("changed_dependencies"))

        invalidated = []
        _invalidated = d.pop("invalidated")
        for invalidated_item_data in _invalidated:
            invalidated_item = ExclusionDto.from_dict(invalidated_item_data)

            invalidated.append(invalidated_item)

        no_longer_selected = cast(list[str], d.pop("no_longer_selected"))

        updated = cast(list[str], d.pop("updated"))

        delta_dto = cls(
            added=added,
            changed_dependencies=changed_dependencies,
            invalidated=invalidated,
            no_longer_selected=no_longer_selected,
            updated=updated,
        )

        delta_dto.additional_properties = d
        return delta_dto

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

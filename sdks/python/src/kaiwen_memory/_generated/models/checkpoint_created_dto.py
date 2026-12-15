from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.checkpoint_dto import CheckpointDto


T = TypeVar("T", bound="CheckpointCreatedDto")


@_attrs_define
class CheckpointCreatedDto:
    """
    Attributes:
        checkpoint (CheckpointDto):
        created (bool): False when nothing changed since the latest checkpoint (that one is returned).
    """

    checkpoint: CheckpointDto
    created: bool
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        checkpoint = self.checkpoint.to_dict()

        created = self.created

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "checkpoint": checkpoint,
                "created": created,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.checkpoint_dto import CheckpointDto

        d = dict(src_dict)
        checkpoint = CheckpointDto.from_dict(d.pop("checkpoint"))

        created = d.pop("created")

        checkpoint_created_dto = cls(
            checkpoint=checkpoint,
            created=created,
        )

        checkpoint_created_dto.additional_properties = d
        return checkpoint_created_dto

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

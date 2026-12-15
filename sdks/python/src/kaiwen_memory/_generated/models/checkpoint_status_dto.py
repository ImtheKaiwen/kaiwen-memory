from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.checkpoint_dto import CheckpointDto


T = TypeVar("T", bound="CheckpointStatusDto")


@_attrs_define
class CheckpointStatusDto:
    """
    Attributes:
        checkpoint (CheckpointDto):
        freshness (str): `current`, `stale` or `needs_review`.
        outdated (bool):
        reasons (list[str]):
    """

    checkpoint: CheckpointDto
    freshness: str
    outdated: bool
    reasons: list[str]
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        checkpoint = self.checkpoint.to_dict()

        freshness = self.freshness

        outdated = self.outdated

        reasons = self.reasons

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "checkpoint": checkpoint,
                "freshness": freshness,
                "outdated": outdated,
                "reasons": reasons,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.checkpoint_dto import CheckpointDto

        d = dict(src_dict)
        checkpoint = CheckpointDto.from_dict(d.pop("checkpoint"))

        freshness = d.pop("freshness")

        outdated = d.pop("outdated")

        reasons = cast(list[str], d.pop("reasons"))

        checkpoint_status_dto = cls(
            checkpoint=checkpoint,
            freshness=freshness,
            outdated=outdated,
            reasons=reasons,
        )

        checkpoint_status_dto.additional_properties = d
        return checkpoint_status_dto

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

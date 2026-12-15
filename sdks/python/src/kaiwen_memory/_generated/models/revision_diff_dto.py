from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.body_diff_dto import BodyDiffDto


T = TypeVar("T", bound="RevisionDiffDto")


@_attrs_define
class RevisionDiffDto:
    """
    Attributes:
        diff (BodyDiffDto):
        memory_id (str):
        to_revision (int):
        from_revision (int | None | Unset):
    """

    diff: BodyDiffDto
    memory_id: str
    to_revision: int
    from_revision: int | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        diff = self.diff.to_dict()

        memory_id = self.memory_id

        to_revision = self.to_revision

        from_revision: int | None | Unset
        if isinstance(self.from_revision, Unset):
            from_revision = UNSET
        else:
            from_revision = self.from_revision

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "diff": diff,
                "memory_id": memory_id,
                "to_revision": to_revision,
            }
        )
        if from_revision is not UNSET:
            field_dict["from_revision"] = from_revision

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.body_diff_dto import BodyDiffDto

        d = dict(src_dict)
        diff = BodyDiffDto.from_dict(d.pop("diff"))

        memory_id = d.pop("memory_id")

        to_revision = d.pop("to_revision")

        def _parse_from_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        from_revision = _parse_from_revision(d.pop("from_revision", UNSET))

        revision_diff_dto = cls(
            diff=diff,
            memory_id=memory_id,
            to_revision=to_revision,
            from_revision=from_revision,
        )

        revision_diff_dto.additional_properties = d
        return revision_diff_dto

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

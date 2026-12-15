from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="ValidityChangeDto")


@_attrs_define
class ValidityChangeDto:
    """
    Attributes:
        depth (int):
        from_ (str):
        memory_id (str):
        path (list[str]):
        reason (str):
        to (str):
        mark_id (None | str | Unset):
    """

    depth: int
    from_: str
    memory_id: str
    path: list[str]
    reason: str
    to: str
    mark_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        depth = self.depth

        from_ = self.from_

        memory_id = self.memory_id

        path = self.path

        reason = self.reason

        to = self.to

        mark_id: None | str | Unset
        if isinstance(self.mark_id, Unset):
            mark_id = UNSET
        else:
            mark_id = self.mark_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "depth": depth,
                "from": from_,
                "memory_id": memory_id,
                "path": path,
                "reason": reason,
                "to": to,
            }
        )
        if mark_id is not UNSET:
            field_dict["mark_id"] = mark_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        depth = d.pop("depth")

        from_ = d.pop("from")

        memory_id = d.pop("memory_id")

        path = cast(list[str], d.pop("path"))

        reason = d.pop("reason")

        to = d.pop("to")

        def _parse_mark_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        mark_id = _parse_mark_id(d.pop("mark_id", UNSET))

        validity_change_dto = cls(
            depth=depth,
            from_=from_,
            memory_id=memory_id,
            path=path,
            reason=reason,
            to=to,
            mark_id=mark_id,
        )

        validity_change_dto.additional_properties = d
        return validity_change_dto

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

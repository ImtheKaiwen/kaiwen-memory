from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.field_change_dto_after_type_0 import FieldChangeDtoAfterType0
    from ..models.field_change_dto_before_type_0 import FieldChangeDtoBeforeType0


T = TypeVar("T", bound="FieldChangeDto")


@_attrs_define
class FieldChangeDto:
    """
    Attributes:
        field (str):
        after (FieldChangeDtoAfterType0 | None | Unset):
        before (FieldChangeDtoBeforeType0 | None | Unset):
    """

    field: str
    after: FieldChangeDtoAfterType0 | None | Unset = UNSET
    before: FieldChangeDtoBeforeType0 | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.field_change_dto_after_type_0 import (
            FieldChangeDtoAfterType0,
        )
        from ..models.field_change_dto_before_type_0 import (
            FieldChangeDtoBeforeType0,
        )

        field = self.field

        after: dict[str, Any] | None | Unset
        if isinstance(self.after, Unset):
            after = UNSET
        elif isinstance(self.after, FieldChangeDtoAfterType0):
            after = self.after.to_dict()
        else:
            after = self.after

        before: dict[str, Any] | None | Unset
        if isinstance(self.before, Unset):
            before = UNSET
        elif isinstance(self.before, FieldChangeDtoBeforeType0):
            before = self.before.to_dict()
        else:
            before = self.before

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "field": field,
            }
        )
        if after is not UNSET:
            field_dict["after"] = after
        if before is not UNSET:
            field_dict["before"] = before

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.field_change_dto_after_type_0 import (
            FieldChangeDtoAfterType0,
        )
        from ..models.field_change_dto_before_type_0 import (
            FieldChangeDtoBeforeType0,
        )

        d = dict(src_dict)
        field = d.pop("field")

        def _parse_after(data: object) -> FieldChangeDtoAfterType0 | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                after_type_0 = FieldChangeDtoAfterType0.from_dict(data)

                return after_type_0
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(FieldChangeDtoAfterType0 | None | Unset, data)

        after = _parse_after(d.pop("after", UNSET))

        def _parse_before(data: object) -> FieldChangeDtoBeforeType0 | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                before_type_0 = FieldChangeDtoBeforeType0.from_dict(data)

                return before_type_0
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(FieldChangeDtoBeforeType0 | None | Unset, data)

        before = _parse_before(d.pop("before", UNSET))

        field_change_dto = cls(
            field=field,
            after=after,
            before=before,
        )

        field_change_dto.additional_properties = d
        return field_change_dto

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

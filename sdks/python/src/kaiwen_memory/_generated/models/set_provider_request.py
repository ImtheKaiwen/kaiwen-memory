from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="SetProviderRequest")


@_attrs_define
class SetProviderRequest:
    """
    Attributes:
        level (str): `trusted`, `external` or `none`.
        name (str):
    """

    level: str
    name: str

    def to_dict(self) -> dict[str, Any]:
        level = self.level

        name = self.name

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "level": level,
                "name": name,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        level = d.pop("level")

        name = d.pop("name")

        set_provider_request = cls(
            level=level,
            name=name,
        )

        return set_provider_request

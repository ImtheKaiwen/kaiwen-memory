from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="SetBindingRequest")


@_attrs_define
class SetBindingRequest:
    """
    Attributes:
        destination (str): `local`, a registered provider name, or `none`.
        principal_id (str):
    """

    destination: str
    principal_id: str

    def to_dict(self) -> dict[str, Any]:
        destination = self.destination

        principal_id = self.principal_id

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "destination": destination,
                "principal_id": principal_id,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        destination = d.pop("destination")

        principal_id = d.pop("principal_id")

        set_binding_request = cls(
            destination=destination,
            principal_id=principal_id,
        )

        return set_binding_request

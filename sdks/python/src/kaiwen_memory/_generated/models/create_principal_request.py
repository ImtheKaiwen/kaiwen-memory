from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CreatePrincipalRequest")


@_attrs_define
class CreatePrincipalRequest:
    """
    Attributes:
        kind (str): `user` or `agent`.
        name (str):
        is_admin (bool | Unset):
    """

    kind: str
    name: str
    is_admin: bool | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        kind = self.kind

        name = self.name

        is_admin = self.is_admin

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "kind": kind,
                "name": name,
            }
        )
        if is_admin is not UNSET:
            field_dict["is_admin"] = is_admin

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        kind = d.pop("kind")

        name = d.pop("name")

        is_admin = d.pop("is_admin", UNSET)

        create_principal_request = cls(
            kind=kind,
            name=name,
            is_admin=is_admin,
        )

        return create_principal_request

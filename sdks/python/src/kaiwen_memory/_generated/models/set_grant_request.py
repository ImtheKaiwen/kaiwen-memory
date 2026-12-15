from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="SetGrantRequest")


@_attrs_define
class SetGrantRequest:
    """
    Attributes:
        admin (bool | Unset):
        read (bool | Unset):
        verify (bool | Unset):
        write (bool | Unset):
    """

    admin: bool | Unset = UNSET
    read: bool | Unset = UNSET
    verify: bool | Unset = UNSET
    write: bool | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        admin = self.admin

        read = self.read

        verify = self.verify

        write = self.write

        field_dict: dict[str, Any] = {}

        field_dict.update({})
        if admin is not UNSET:
            field_dict["admin"] = admin
        if read is not UNSET:
            field_dict["read"] = read
        if verify is not UNSET:
            field_dict["verify"] = verify
        if write is not UNSET:
            field_dict["write"] = write

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        admin = d.pop("admin", UNSET)

        read = d.pop("read", UNSET)

        verify = d.pop("verify", UNSET)

        write = d.pop("write", UNSET)

        set_grant_request = cls(
            admin=admin,
            read=read,
            verify=verify,
            write=write,
        )

        return set_grant_request

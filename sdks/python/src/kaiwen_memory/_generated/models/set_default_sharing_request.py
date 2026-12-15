from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="SetDefaultSharingRequest")


@_attrs_define
class SetDefaultSharingRequest:
    """
    Attributes:
        principal_id (str):
        privacy (str): Label for records this agent principal creates from now on.
    """

    principal_id: str
    privacy: str

    def to_dict(self) -> dict[str, Any]:
        principal_id = self.principal_id

        privacy = self.privacy

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "principal_id": principal_id,
                "privacy": privacy,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        principal_id = d.pop("principal_id")

        privacy = d.pop("privacy")

        set_default_sharing_request = cls(
            principal_id=principal_id,
            privacy=privacy,
        )

        return set_default_sharing_request

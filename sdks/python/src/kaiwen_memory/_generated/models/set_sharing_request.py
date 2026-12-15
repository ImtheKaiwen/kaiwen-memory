from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="SetSharingRequest")


@_attrs_define
class SetSharingRequest:
    """
    Attributes:
        privacy (str): `local_only`, `trusted_agents` or `shareable`.
    """

    privacy: str

    def to_dict(self) -> dict[str, Any]:
        privacy = self.privacy

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "privacy": privacy,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        privacy = d.pop("privacy")

        set_sharing_request = cls(
            privacy=privacy,
        )

        return set_sharing_request

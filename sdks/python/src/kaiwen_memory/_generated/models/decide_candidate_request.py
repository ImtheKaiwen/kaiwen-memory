from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="DecideCandidateRequest")


@_attrs_define
class DecideCandidateRequest:
    """
    Attributes:
        action (str): `approve` or `reject`.
    """

    action: str

    def to_dict(self) -> dict[str, Any]:
        action = self.action

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "action": action,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        action = d.pop("action")

        decide_candidate_request = cls(
            action=action,
        )

        return decide_candidate_request

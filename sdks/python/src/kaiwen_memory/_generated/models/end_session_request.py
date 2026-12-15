from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="EndSessionRequest")


@_attrs_define
class EndSessionRequest:
    """
    Attributes:
        interrupted (bool | Unset):
    """

    interrupted: bool | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        interrupted = self.interrupted

        field_dict: dict[str, Any] = {}

        field_dict.update({})
        if interrupted is not UNSET:
            field_dict["interrupted"] = interrupted

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        interrupted = d.pop("interrupted", UNSET)

        end_session_request = cls(
            interrupted=interrupted,
        )

        return end_session_request

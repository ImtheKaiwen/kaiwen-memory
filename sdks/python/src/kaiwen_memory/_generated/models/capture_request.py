from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="CaptureRequest")


@_attrs_define
class CaptureRequest:
    """
    Attributes:
        path (str): Absolute path of ONE transcript file inside an authorized directory.
        session_id (str):
    """

    path: str
    session_id: str

    def to_dict(self) -> dict[str, Any]:
        path = self.path

        session_id = self.session_id

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "path": path,
                "session_id": session_id,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        path = d.pop("path")

        session_id = d.pop("session_id")

        capture_request = cls(
            path=path,
            session_id=session_id,
        )

        return capture_request

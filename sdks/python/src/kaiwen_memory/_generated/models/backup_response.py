from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="BackupResponse")


@_attrs_define
class BackupResponse:
    """
    Attributes:
        bytes_ (int):
        path (str):
        schema_version (int):
        sha256 (str):
    """

    bytes_: int
    path: str
    schema_version: int
    sha256: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        bytes_ = self.bytes_

        path = self.path

        schema_version = self.schema_version

        sha256 = self.sha256

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "bytes": bytes_,
                "path": path,
                "schema_version": schema_version,
                "sha256": sha256,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        bytes_ = d.pop("bytes")

        path = d.pop("path")

        schema_version = d.pop("schema_version")

        sha256 = d.pop("sha256")

        backup_response = cls(
            bytes_=bytes_,
            path=path,
            schema_version=schema_version,
            sha256=sha256,
        )

        backup_response.additional_properties = d
        return backup_response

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

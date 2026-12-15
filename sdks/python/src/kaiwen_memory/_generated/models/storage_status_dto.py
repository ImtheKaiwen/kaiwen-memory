from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="StorageStatusDto")


@_attrs_define
class StorageStatusDto:
    """
    Attributes:
        commits (int):
        database_bytes (int):
        foreign_keys (bool):
        integrity (str):
        journal_mode (str):
        memories (int):
        normalization (str):
        schema_version (int):
        synchronous (str):
        wal_bytes (int):
        workspaces (int):
    """

    commits: int
    database_bytes: int
    foreign_keys: bool
    integrity: str
    journal_mode: str
    memories: int
    normalization: str
    schema_version: int
    synchronous: str
    wal_bytes: int
    workspaces: int
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        commits = self.commits

        database_bytes = self.database_bytes

        foreign_keys = self.foreign_keys

        integrity = self.integrity

        journal_mode = self.journal_mode

        memories = self.memories

        normalization = self.normalization

        schema_version = self.schema_version

        synchronous = self.synchronous

        wal_bytes = self.wal_bytes

        workspaces = self.workspaces

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "commits": commits,
                "database_bytes": database_bytes,
                "foreign_keys": foreign_keys,
                "integrity": integrity,
                "journal_mode": journal_mode,
                "memories": memories,
                "normalization": normalization,
                "schema_version": schema_version,
                "synchronous": synchronous,
                "wal_bytes": wal_bytes,
                "workspaces": workspaces,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        commits = d.pop("commits")

        database_bytes = d.pop("database_bytes")

        foreign_keys = d.pop("foreign_keys")

        integrity = d.pop("integrity")

        journal_mode = d.pop("journal_mode")

        memories = d.pop("memories")

        normalization = d.pop("normalization")

        schema_version = d.pop("schema_version")

        synchronous = d.pop("synchronous")

        wal_bytes = d.pop("wal_bytes")

        workspaces = d.pop("workspaces")

        storage_status_dto = cls(
            commits=commits,
            database_bytes=database_bytes,
            foreign_keys=foreign_keys,
            integrity=integrity,
            journal_mode=journal_mode,
            memories=memories,
            normalization=normalization,
            schema_version=schema_version,
            synchronous=synchronous,
            wal_bytes=wal_bytes,
            workspaces=workspaces,
        )

        storage_status_dto.additional_properties = d
        return storage_status_dto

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

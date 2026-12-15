from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="TagDto")


@_attrs_define
class TagDto:
    """
    Attributes:
        commit_id (str):
        commit_seq (int):
        created_at (str):
        created_by (str):
        message (str):
        name (str):
    """

    commit_id: str
    commit_seq: int
    created_at: str
    created_by: str
    message: str
    name: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        commit_id = self.commit_id

        commit_seq = self.commit_seq

        created_at = self.created_at

        created_by = self.created_by

        message = self.message

        name = self.name

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "commit_id": commit_id,
                "commit_seq": commit_seq,
                "created_at": created_at,
                "created_by": created_by,
                "message": message,
                "name": name,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        commit_id = d.pop("commit_id")

        commit_seq = d.pop("commit_seq")

        created_at = d.pop("created_at")

        created_by = d.pop("created_by")

        message = d.pop("message")

        name = d.pop("name")

        tag_dto = cls(
            commit_id=commit_id,
            commit_seq=commit_seq,
            created_at=created_at,
            created_by=created_by,
            message=message,
            name=name,
        )

        tag_dto.additional_properties = d
        return tag_dto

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

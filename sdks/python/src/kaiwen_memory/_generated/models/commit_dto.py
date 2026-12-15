from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CommitDto")


@_attrs_define
class CommitDto:
    """
    Attributes:
        author (str):
        commit_id (str):
        created_at (str):
        message (str):
        seq (int): Per-workspace linear sequence number.
        workspace_id (str):
        parent_commit_id (None | str | Unset):
    """

    author: str
    commit_id: str
    created_at: str
    message: str
    seq: int
    workspace_id: str
    parent_commit_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        author = self.author

        commit_id = self.commit_id

        created_at = self.created_at

        message = self.message

        seq = self.seq

        workspace_id = self.workspace_id

        parent_commit_id: None | str | Unset
        if isinstance(self.parent_commit_id, Unset):
            parent_commit_id = UNSET
        else:
            parent_commit_id = self.parent_commit_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "author": author,
                "commit_id": commit_id,
                "created_at": created_at,
                "message": message,
                "seq": seq,
                "workspace_id": workspace_id,
            }
        )
        if parent_commit_id is not UNSET:
            field_dict["parent_commit_id"] = parent_commit_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        author = d.pop("author")

        commit_id = d.pop("commit_id")

        created_at = d.pop("created_at")

        message = d.pop("message")

        seq = d.pop("seq")

        workspace_id = d.pop("workspace_id")

        def _parse_parent_commit_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        parent_commit_id = _parse_parent_commit_id(d.pop("parent_commit_id", UNSET))

        commit_dto = cls(
            author=author,
            commit_id=commit_id,
            created_at=created_at,
            message=message,
            seq=seq,
            workspace_id=workspace_id,
            parent_commit_id=parent_commit_id,
        )

        commit_dto.additional_properties = d
        return commit_dto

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

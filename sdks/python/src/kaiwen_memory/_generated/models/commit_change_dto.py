from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CommitChangeDto")


@_attrs_define
class CommitChangeDto:
    """
    Attributes:
        after_revision (int):
        memory_id (str):
        op (str): `create`, `update`, `archive`, `revalidate`, `revert`.
        title (str):
        before_revision (int | None | Unset):
    """

    after_revision: int
    memory_id: str
    op: str
    title: str
    before_revision: int | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        after_revision = self.after_revision

        memory_id = self.memory_id

        op = self.op

        title = self.title

        before_revision: int | None | Unset
        if isinstance(self.before_revision, Unset):
            before_revision = UNSET
        else:
            before_revision = self.before_revision

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "after_revision": after_revision,
                "memory_id": memory_id,
                "op": op,
                "title": title,
            }
        )
        if before_revision is not UNSET:
            field_dict["before_revision"] = before_revision

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        after_revision = d.pop("after_revision")

        memory_id = d.pop("memory_id")

        op = d.pop("op")

        title = d.pop("title")

        def _parse_before_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        before_revision = _parse_before_revision(d.pop("before_revision", UNSET))

        commit_change_dto = cls(
            after_revision=after_revision,
            memory_id=memory_id,
            op=op,
            title=title,
            before_revision=before_revision,
        )

        commit_change_dto.additional_properties = d
        return commit_change_dto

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

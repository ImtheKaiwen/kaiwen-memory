from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="ValidityMarkDto")


@_attrs_define
class ValidityMarkDto:
    """
    Attributes:
        created_at (str):
        depth (int):
        id (str):
        kind (str): `needs_review`, `disputed` or `superseded`.
        path (list[str]):
        reason (str):
        relation_id (None | str | Unset):
        trigger_memory_id (None | str | Unset):
        trigger_revision (int | None | Unset):
    """

    created_at: str
    depth: int
    id: str
    kind: str
    path: list[str]
    reason: str
    relation_id: None | str | Unset = UNSET
    trigger_memory_id: None | str | Unset = UNSET
    trigger_revision: int | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        created_at = self.created_at

        depth = self.depth

        id = self.id

        kind = self.kind

        path = self.path

        reason = self.reason

        relation_id: None | str | Unset
        if isinstance(self.relation_id, Unset):
            relation_id = UNSET
        else:
            relation_id = self.relation_id

        trigger_memory_id: None | str | Unset
        if isinstance(self.trigger_memory_id, Unset):
            trigger_memory_id = UNSET
        else:
            trigger_memory_id = self.trigger_memory_id

        trigger_revision: int | None | Unset
        if isinstance(self.trigger_revision, Unset):
            trigger_revision = UNSET
        else:
            trigger_revision = self.trigger_revision

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "created_at": created_at,
                "depth": depth,
                "id": id,
                "kind": kind,
                "path": path,
                "reason": reason,
            }
        )
        if relation_id is not UNSET:
            field_dict["relation_id"] = relation_id
        if trigger_memory_id is not UNSET:
            field_dict["trigger_memory_id"] = trigger_memory_id
        if trigger_revision is not UNSET:
            field_dict["trigger_revision"] = trigger_revision

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        created_at = d.pop("created_at")

        depth = d.pop("depth")

        id = d.pop("id")

        kind = d.pop("kind")

        path = cast(list[str], d.pop("path"))

        reason = d.pop("reason")

        def _parse_relation_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        relation_id = _parse_relation_id(d.pop("relation_id", UNSET))

        def _parse_trigger_memory_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        trigger_memory_id = _parse_trigger_memory_id(d.pop("trigger_memory_id", UNSET))

        def _parse_trigger_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        trigger_revision = _parse_trigger_revision(d.pop("trigger_revision", UNSET))

        validity_mark_dto = cls(
            created_at=created_at,
            depth=depth,
            id=id,
            kind=kind,
            path=path,
            reason=reason,
            relation_id=relation_id,
            trigger_memory_id=trigger_memory_id,
            trigger_revision=trigger_revision,
        )

        validity_mark_dto.additional_properties = d
        return validity_mark_dto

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
